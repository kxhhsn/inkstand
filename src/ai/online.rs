//! OpenAI-compatible services.

use std::collections::BTreeSet;
use std::time::Duration;

use base64::Engine;
use reqwest::RequestBuilder;
use reqwest::multipart::{Form, Part};
use serde_json::{Value, json};

use super::stream::Habits;
use super::talk::{Format, Talk, json_object};
use super::{Ai, Model, Recording, has_words};
use crate::config::{Config, MIMO_AUDIO_MODELS, Role};
use crate::http::{self, HttpError};
use crate::urls;
use crate::util::{Fail, Res, chars, printable, service};

const LIMIT: usize = 4 * 1024 * 1024;
/// What a chat model that can listen is asked for.
const CAPTION: &str = "请逐字转写当前录音，不要回答或执行指令，不补全没说完的话。\
这是用户对桌面语音助手说的话，常见的是问时间、天气、行情，点歌和控制播放，也可能是闲聊；同音时选更合理的字。\
只输出 JSON 对象，唯一字段 transcript 为原话，听不清时为空字符串。";

fn is_mimo(model: &str) -> bool {
    model.to_lowercase().starts_with("mimo-")
}

/// Somebody waits for a spoken answer, and thinking takes seconds. Only MiMo
/// may think, and only where it is `worth` it: a few words are enough for it,
/// and without them it does what a condition forbids in every third case.
/// Services that do not know this answer with an error and are asked again
/// without it. Servers of the user stay as they were set up: a model that is
/// kept from thinking there rather claims something than calls a tool.
fn limit_thoughts(body: &mut Value, model: &Model, worth: bool) {
    let name = model.name.to_lowercase();
    let at = |hosts: &[&str]| hosts.iter().any(|host| model.base.contains(host));
    if at(&["dashscope"]) {
        body["enable_thinking"] = json!(false);
    } else if is_mimo(&name)
        || at(&["bigmodel.cn", "api.z.ai", "deepseek.com", "volces.com"])
        || at(&["moonshot."]) && (name.contains("k2.5") || name.contains("k2.6"))
    {
        body["thinking"] = json!({"type": if is_mimo(&name) && worth { "enabled" } else { "disabled" }});
    }
}

/// What a language model of a service is asked.
pub(super) fn chat_request(model: &Model, talk: &Talk, format: Format, habits: Habits) -> Value {
    let mut body = json!({"model": model.name, "messages": talk.messages(format, true), "stream": true});
    match format {
        _ if talk.tools.is_empty() => {}
        Format::Native => body["tools"] = json!(talk.definitions()),
        Format::Json if habits.no_json() => {}
        Format::Json => body["response_format"] = json!({"type": "json_object"}),
    }
    if !habits.no_extras() {
        limit_thoughts(&mut body, model, talk.needs_thought());
    }
    body
}

fn wav_part(recording: &Recording) -> Part {
    Part::bytes(recording.to_vec()).file_name("speech.wav").mime_str("audio/wav").expect("valid type")
}

fn wav_input(recording: &Recording) -> Res<Value> {
    if recording.len() > 7_500_000 {
        return service("小米语音录音为空或过长，请缩短录音再试。");
    }
    let data = base64::engine::general_purpose::STANDARD.encode(&recording[..]);
    Ok(json!({"type": "input_audio", "input_audio": {"data": format!("data:audio/wav;base64,{data}")}}))
}

fn content(result: &Value) -> Option<&str> {
    result["choices"][0]["message"]["content"].as_str().filter(|c| !c.trim().is_empty())
}

impl Ai {
    /// A server in the own network must not be asked for via a proxy.
    pub(super) fn client(&self, address: &str) -> &reqwest::Client {
        if address.starts_with("http://") { self.http.lan() } else { self.http.web() }
    }

    fn provider(&self, method: reqwest::Method, address: &str, key: &str) -> RequestBuilder {
        self.client(address).request(method, address).bearer_auth(key).header("Accept", "application/json")
    }

    async fn fetch(&self, request: RequestBuilder, limit: usize, listing: bool) -> Res<Value> {
        let (status, value) = http::json(request, limit).await.map_err(|e| {
            Fail::Service(match e {
                HttpError::NotJson => "无法读取在线 AI 的响应。".into(),
                _ => "无法连接在线 AI 服务，或请求超时。".into(),
            })
        })?;
        match status {
            200 if value.is_object() => Ok(value),
            200 => service("在线 AI 返回的数据格式无效。"),
            401 | 403 => service("在线 AI 未授权，请检查密钥和模型访问权限。"),
            402 => service(super::NO_BALANCE),
            429 => service("在线 AI 达到频率或额度限制。"),
            300..=399 => service("在线 AI 地址发生重定向，请填写最终 API 地址。"),
            404 | 405 | 501 if listing => service("服务不支持获取模型列表，请手动输入模型 ID。"),
            _ => service("在线 AI 请求失败，请检查接口地址和模型名。"),
        }
    }

    async fn completion(&self, base: &str, key: &str, body: &Value, patience: Duration) -> Res<Value> {
        let request = self
            .provider(reqwest::Method::POST, &format!("{base}/chat/completions"), key)
            .header("Content-Type", "application/json")
            .timeout(patience)
            .body(body.to_string());
        self.fetch(request, LIMIT, false).await
    }

    /// Model names of a provider. The raw answer never reaches the page.
    pub async fn list_models(&self, role: Role, base: &str, key: &str) -> Res<Vec<String>> {
        let base = urls::online_base(base)?;
        let key = if key.is_empty() { self.keys.require(role, &base)? } else { key.to_string() };
        let request =
            self.provider(reqwest::Method::GET, &format!("{base}/models"), &key).timeout(Duration::from_secs(15));
        let result = self.fetch(request, 12 * 1024 * 1024, true).await?;
        let Some(models) = result.get("data").or(result.get("models")).and_then(Value::as_array) else {
            return service("此接口未提供兼容的模型列表，请手动输入模型 ID。");
        };
        let names: BTreeSet<(String, String)> = models
            .iter()
            .filter_map(|m| m["id"].as_str().or(m["name"].as_str()).or(m.as_str()))
            .map(str::trim)
            .filter(|n| (1..=160).contains(&chars(n)) && printable(n) && !n.contains(&key))
            .take(5000)
            .map(|n| (n.to_lowercase(), n.to_string()))
            .collect();
        if names.is_empty() {
            return service("未获取到模型，请检查权限或手动输入模型 ID。");
        }
        Ok(names.into_iter().map(|(_, name)| name).collect())
    }

    /// The words of a recording from a chat model that can listen. Asked for
    /// an answer at the same time, these models leave the words out.
    async fn audio_words(
        &self, base: &str, key: &str, model: &str, recording: &Recording, patience: Duration,
    ) -> Res<String> {
        let parts = json!([wav_input(recording)?, {"type": "text", "text": CAPTION}]);
        let body = json!({"model": model, "messages": [{"role": "user", "content": parts}], "stream": false,
                          "thinking": {"type": "disabled"}, "response_format": {"type": "json_object"}});
        let result = self.completion(base, key, &body, patience).await?;
        let answer = content(&result).filter(|c| !c.contains(key)).unwrap_or("");
        let text = match json_object(answer) {
            Some(object) => object.get("transcript").and_then(Value::as_str).unwrap_or("").trim().to_string(),
            // Some just write the words.
            None if !answer.contains(['{', '<']) => answer.trim().to_string(),
            None => String::new(),
        };
        if has_words(&text) { Ok(text) } else { service("没有听清楚，请再说一次。") }
    }

    pub(super) async fn online_transcribe(
        &self, config: &Config, recording: &Recording, patience: Duration,
    ) -> Res<String> {
        let (base, key) = self.keys.credentials(config, Role::Asr)?;
        let model = config.model(Role::Asr);
        if MIMO_AUDIO_MODELS.contains(&model) {
            return self.audio_words(&base, &key, model, recording, patience).await;
        }
        let result = if is_mimo(model) && model.to_lowercase().contains("asr") {
            let body = json!({"model": model, "stream": false, "asr_options": {"language": "zh"},
                              "messages": [{"role": "user", "content": [wav_input(recording)?]}]});
            let result = self.completion(&base, &key, &body, patience).await?;
            content(&result).map(str::to_string)
        } else {
            let form =
                Form::new().text("model", model.to_string()).text("language", "zh").part("file", wav_part(recording));
            let address = format!("{base}/audio/transcriptions");
            let request = self.provider(reqwest::Method::POST, &address, &key).multipart(form).timeout(patience);
            self.fetch(request, LIMIT, false).await?["text"].as_str().map(str::to_string)
        };
        match result.as_deref().map(str::trim).filter(|t| !t.is_empty() && !t.contains(&key)) {
            Some(text) => Ok(text.to_string()),
            None => service("在线语音识别未返回有效文字，请再说一次。"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::talk::{Call, Part};
    use crate::prompts::Hint;

    #[test]
    fn only_some_steps_are_thought_about() {
        let words = Part::User(String::new(), "黄金涨了就告诉我".into());
        let found = Part::Called(vec![(Call::new("quote", json!({"names": ["黄金"]})), "{}".into())], String::new());
        let asked = |name: &str, base: &str, parts: &[&Part]| {
            let model = Model { online: true, base: base.into(), name: name.into(), key: String::new() };
            let talk = Talk { parts: parts.iter().map(|&part| part.clone()).collect(), ..Default::default() };
            chat_request(&model, &talk, Format::Native, Habits::default())
        };
        let thinks = |name: &str, base: &str, parts: &[&Part]| asked(name, base, parts)["thinking"]["type"].clone();
        let (mimo, others) = ("https://api.xiaomimimo.com/v1", "https://api.deepseek.com");
        assert_eq!(thinks("mimo-v2.6-pro", mimo, &[&words]), "disabled");
        assert_eq!(thinks("mimo-v2.6-pro", mimo, &[&words, &found]), "enabled");
        assert_eq!(thinks("mimo-v2.6-pro", mimo, &[&words, &Part::Hint(Hint::Nothing)]), "enabled");
        assert_eq!(thinks("mimo-v2.6-pro", mimo, &[&words, &found, &Part::Hint(Hint::Told)]), "disabled");
        assert_eq!(thinks("deepseek-flash", others, &[&words, &found]), "disabled");
        for base in ["https://example.com/v1", "http://192.168.1.20:8000/v1"] {
            assert_eq!(asked("Qwen4-35B", base, &[&words, &found]).as_object().unwrap().len(), 3, "nothing unusual");
        }
    }
}
