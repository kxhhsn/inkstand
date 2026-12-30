//! Models on the user's own Ollama server.

use std::time::Duration;

use reqwest::multipart::{Form, Part};
use serde_json::{Value, json};

use super::stream::LOADING;
use super::talk::{Format, Talk};
use super::{Ai, Model, Recording};
use crate::config::{Config, Role};
use crate::http;
use crate::util::{Res, service};

const LIMIT: usize = 4 * 1024 * 1024;

/// Memory use of the models that are loaded right now.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub struct Loaded {
    pub loaded_bytes: Option<u64>,
    pub models: Vec<String>,
    pub status: String,
}

fn names(list: &Value) -> Vec<String> {
    list.as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect()
}

/// What a language model on the own server is asked.
pub(super) fn chat_request(config: &Config, model: &Model, talk: &Talk, format: Format) -> Value {
    let options = json!({"num_ctx": config.local_context, "num_predict": 1024, "temperature": 0});
    let mut body = json!({"model": model.name, "stream": true, "think": false, "options": options,
        "messages": talk.messages(format, false)});
    match format {
        _ if talk.tools.is_empty() => {}
        Format::Native => body["tools"] = json!(talk.definitions()),
        Format::Json => {
            let call = json!({"type": "object", "required": ["tool", "args"],
                "properties": {"tool": {"type": "string"}, "args": {"type": "object"}}});
            body["format"] = json!({"type": "object", "properties": {"calls": {"type": "array", "items": call},
                "finish": {"type": "boolean"}, "say": {"type": "string"}}});
        }
    }
    body
}

impl Ai {
    pub(super) async fn local_transcribe(
        &self, config: &Config, recording: &Recording, patience: Duration,
    ) -> Res<String> {
        let file = Part::bytes(recording.to_vec()).file_name("speech.wav").mime_str("audio/wav").expect("valid type");
        let model = config.model(Role::Asr).to_string();
        let form = Form::new().text("model", model).text("language", "zh").part("file", file);
        let address = format!("{}/v1/audio/transcriptions", config.ollama_url);
        let request = self.http.lan().post(address).multipart(form).timeout(patience);
        match http::json(request, LIMIT).await {
            Ok((200, value)) => Ok(value["text"].as_str().unwrap_or("").to_string()),
            _ => service("本机的语音识别没有回应。请在“AI 模型”页检查语音识别服务。"),
        }
    }

    /// Let the own server load the model that listens or speaks a moment before
    /// it is needed. One that is loaded already answers at once. The model of
    /// the conversation is left alone: it has a context of its own length, for
    /// which it would have to be loaded once more.
    pub async fn load(&self, config: &Config, role: Role) {
        let model = config.model(role);
        let talks = !config.online_chat() && model == config.model(Role::Chat);
        if config.source(role) == "local" && !model.is_empty() && !talks {
            let body = json!({"model": model, "stream": false}).to_string();
            let request = self.http.lan().post(format!("{}/api/generate", config.ollama_url));
            let _ = request.header("Content-Type", "application/json").body(body).timeout(LOADING).send().await;
        }
    }

    pub async fn loaded_models(&self, config: &Config) -> Option<Loaded> {
        let request = self.http.lan().get(format!("{}/api/ps", config.ollama_url)).timeout(Duration::from_secs(4));
        let (200, value) = http::json(request, LIMIT).await.ok()? else { return None };
        let models = value["models"].as_array()?;
        Some(Loaded {
            loaded_bytes: Some(models.iter().filter_map(|m| m["size"].as_u64()).sum()),
            models: models.iter().filter_map(|m| m["name"].as_str().map(String::from)).collect(),
            status: "模型驻留大小，非容器内存峰值".into(),
        })
    }

    /// The installed models for the settings page, each with what it can do as
    /// far as the server tells: `tools`, `audio` for one that listens, `speech`
    /// for one that speaks.
    pub async fn local_models(&self, base: &str) -> Res<Vec<(String, Vec<String>)>> {
        let request = self.http.lan().get(format!("{base}/api/tags")).timeout(Duration::from_secs(6));
        let Ok((200, value)) = http::json(request, LIMIT).await else {
            return service("无法连接 Ollama，请检查地址并确认服务已启动。");
        };
        let models = value["models"].as_array().into_iter().flatten();
        let mut models: Vec<_> =
            models.filter_map(|m| Some((m["name"].as_str()?.to_string(), names(&m["capabilities"])))).collect();
        models.sort_by_key(|(name, _)| name.to_lowercase());
        Ok(models)
    }

    /// The voices of a model that speaks, as far as the server tells.
    pub async fn local_voices(&self, base: &str, model: &str) -> Res<Vec<String>> {
        let request = self.http.lan().post(format!("{base}/api/show")).timeout(Duration::from_secs(6));
        let request = request.header("Content-Type", "application/json").body(json!({"model": model}).to_string());
        match http::json(request, LIMIT).await {
            Ok((200, value)) => Ok(names(&value["voices"])),
            _ => service("无法读取这个模型的音色。"),
        }
    }
}
