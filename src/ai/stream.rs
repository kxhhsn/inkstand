//! Answers of language models, read while they are still being written.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use reqwest::{RequestBuilder, Response};
use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio::time::{timeout, timeout_at};

use super::talk::{Decision, Format, Part, Reader, Talk};
use super::{Ai, Model, online};
use crate::config::{Config, Role};
use crate::util::{Fail, Res, chars, service};

/// A model on this computer may have to be loaded first.
pub(super) const LOADING: Duration = Duration::from_secs(90);
/// Services now and then leave a single request lying for minutes, while the
/// next one is answered in a second. So whoever is silent for this long is
/// asked once more.
const SOON: Duration = Duration::from_secs(8);
const FIRST: Duration = Duration::from_secs(60);
const NEXT: Duration = Duration::from_secs(45);
const LIMIT: usize = 4 * 1024 * 1024;
/// A busy service is asked again after these times. Nothing has happened yet,
/// so this does no harm.
const AGAIN: [Duration; 2] = [Duration::from_millis(600), Duration::from_millis(1600)];

/// Characters of a sentence in which a model announces what it will do.
const ANNOUNCEMENT: usize = 40;

/// Whether these words are an answer already. Many models first say in one
/// short sentence what they are about to do, and then call the tool.
fn is_answer(words: &str) -> bool {
    let words = words.trim_start();
    let more = words.split_once(['。', '！', '？', '!', '?', '\n']).is_some_and(|(_, rest)| super::has_words(rest));
    more || chars(words) > ANNOUNCEMENT
}

/// What a service or a model turned out not to know.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Habits {
    /// Calls of tools, so it gets the JSON format instead.
    no_calls: bool,
    /// Earlier calls in a question that offers no tools any more. It gets them
    /// as text.
    no_past: bool,
    /// The request to answer with JSON only.
    no_json: bool,
    /// The request not to think for long.
    no_extras: bool,
    /// The question how much was used.
    no_usage: bool,
    /// A quick beginning, so that its silence says nothing.
    no_haste: bool,
}

impl Habits {
    pub fn no_json(self) -> bool {
        self.no_json
    }

    pub fn no_extras(self) -> bool {
        self.no_extras
    }
}

/// How a request went, for whoever wants to know.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Effort {
    pub model: String,
    pub json: bool,
    /// Milliseconds until the first piece and until the end.
    pub first: u64,
    pub all: u64,
    pub usage: Value,
}

/// Why there is no answer. The status is 0 if it was in the answer itself.
fn refusal(online: bool, status: u16) -> Fail {
    Fail::Service(match status {
        404 if !online => "本机没有这个对话模型，请在“AI 模型”页重新选择。".into(),
        0 if !online => "无法完成本地模型请求。".into(),
        _ if !online => format!("无法完成本地模型请求（HTTP {status}）。"),
        401 | 403 => "在线 AI 未授权，请检查密钥和模型访问权限。".into(),
        402 => super::NO_BALANCE.into(),
        429 => "在线 AI 达到频率或额度限制，请稍后再试。".into(),
        300..=399 => "在线 AI 地址发生重定向，请填写最终 API 地址。".into(),
        500..=599 => "在线 AI 服务暂时不可用，请稍后再试。".into(),
        _ => "在线 AI 请求失败，请检查接口地址和模型名。".into(),
    })
}

fn broken(online: bool) -> Fail {
    Fail::Service(if online { "无法连接在线 AI 服务，或请求超时。" } else { "无法完成本地模型请求。" }.into())
}

/// An answer that is still being written.
struct Stream {
    response: Response,
    format: Format,
    buffer: Vec<u8>,
    total: usize,
    over: bool,
}

impl Stream {
    fn new(response: Response, format: Format) -> Self {
        Self { response, format, buffer: Vec::new(), total: 0, over: false }
    }

    /// The next line that says something, or nothing at the end. Empty lines
    /// and remarks only mean that the connection is still there.
    async fn line(&mut self, online: bool) -> Res<Option<Vec<u8>>> {
        loop {
            while let Some(end) = self.buffer.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = self.buffer.drain(..=end).collect();
                let line = line.trim_ascii();
                if !line.is_empty() && !line.starts_with(b":") {
                    return Ok(Some(line.to_vec()));
                }
            }
            if self.over {
                return Ok(None);
            }
            match self.response.chunk().await.map_err(|_| broken(online))? {
                Some(chunk) => {
                    self.total += chunk.len();
                    self.buffer.extend_from_slice(&chunk);
                }
                None => {
                    self.buffer.push(b'\n');
                    self.over = true;
                }
            }
            if self.total > LIMIT {
                return service("回答内容过长。");
            }
        }
    }
}

/// Collects the pieces of a streamed chat message.
#[derive(Default)]
struct Collector {
    content: String,
    reasoning: String,
    calls: Vec<Value>,
    usage: Value,
    finished: bool,
    /// The service did not want to answer this.
    withheld: bool,
}

impl Collector {
    /// Take one line of the answer and return the text in it.
    fn read(&mut self, line: &[u8], online: bool) -> Res<String> {
        let line = line.trim_ascii();
        let line = if online { line.strip_prefix(b"data:").unwrap_or(line).trim_ascii() } else { line };
        self.finished |= line == b"[DONE]";
        let Ok(event) = serde_json::from_slice::<Value>(line) else { return Ok(String::new()) };
        if event.get("error").is_some_and(|e| !e.is_null()) {
            return Err(refusal(online, 0));
        }
        if event["usage"].is_object() {
            self.usage = event["usage"].clone();
        }
        let piece = if online {
            let choice = &event["choices"][0];
            self.finished |= choice["finish_reason"].is_string();
            self.withheld |= matches!(choice["finish_reason"].as_str(), Some("content_filter" | "sensitive"));
            // A service without streaming answers with a whole message.
            if choice["delta"].is_object() { &choice["delta"] } else { &choice["message"] }
        } else {
            if event["done"] == true {
                self.finished = true;
                self.usage = json!({"prompt_tokens": event["prompt_eval_count"],
                    "completion_tokens": event["eval_count"]});
            }
            &event["message"]
        };
        Ok(self.add(piece))
    }

    /// Add a piece and return its text.
    fn add(&mut self, piece: &Value) -> String {
        if let Some(text) = piece["reasoning_content"].as_str() {
            self.reasoning.push_str(text);
        }
        for call in piece["tool_calls"].as_array().into_iter().flatten() {
            match call["index"].as_u64().map(|i| i as usize) {
                // Online services send arguments in fragments of a string.
                Some(index) if index < 16 => {
                    while self.calls.len() <= index {
                        self.calls.push(json!({"function": {"name": "", "arguments": ""}}));
                    }
                    let target = &mut self.calls[index];
                    for field in ["name", "arguments"] {
                        if let Some(part) = call["function"][field].as_str() {
                            let known = target["function"][field].as_str().unwrap_or("").to_string();
                            target["function"][field] = json!(known + part);
                        }
                    }
                }
                Some(_) => {}
                None => self.calls.push(call.clone()),
            }
        }
        let text = piece["content"].as_str().unwrap_or("").to_string();
        self.content.push_str(&text);
        text
    }
}

impl Ai {
    /// How a model is asked to use tools, by its identifier.
    pub fn format(&self, config: &Config, id: &str) -> Format {
        let json = match config.call_format.as_str() {
            "native" => false,
            "json" => true,
            _ => self.habit(id).no_calls || config.json_for == id,
        };
        if json { Format::Json } else { Format::Native }
    }

    fn habit(&self, id: &str) -> Habits {
        self.habits.lock().get(id).copied().unwrap_or_default()
    }

    fn learn(&self, model: &Model, change: impl FnOnce(&mut Habits)) {
        change(self.habits.lock().entry(model.id()).or_default());
    }

    /// Ask a model what to do next. What it says is passed on as soon as it is
    /// written. With `check` nothing is passed on, and it is stopped as soon as
    /// it does not only announce a call but gives an answer.
    pub async fn decide(
        &self, config: &Config, talk: &Talk, check: bool, words: &mpsc::Sender<String>,
    ) -> Res<(Decision, Effort)> {
        self.ask(config, &self.model(config)?, talk, check, words).await
    }

    /// Let a server read a conversation whose next question is still missing.
    /// It goes on from there when it is asked for real. A model that is not in
    /// the memory yet is loaded with this.
    pub async fn read_ahead(&self, config: &Config, talk: &Talk) {
        let Ok(model) = self.model(config) else { return };
        let patience = if model.online { FIRST } else { LOADING };
        // Some servers insist that the user has the last word.
        for last in [None, Some(Part::User(String::new(), "……".into()))] {
            let mut talk = talk.clone();
            talk.parts.extend(last);
            let (_, mut body) = self.question(config, &model, &talk);
            // It has to write something, but nobody will read it.
            body["stream"] = json!(false);
            if model.online {
                body["max_tokens"] = json!(1);
            } else {
                body["options"]["num_predict"] = json!(1);
            }
            let Ok(response) = self.post(&model, &body).timeout(patience).send().await else { return };
            let refused = matches!(response.status().as_u16(), 400 | 422 | 500);
            let _ = crate::http::body(response, LIMIT).await;
            if !refused {
                return;
            }
        }
    }

    /// The format in which a model is asked, and what it is asked.
    fn question(&self, config: &Config, model: &Model, talk: &Talk) -> (Format, Value) {
        let habits = self.habit(&model.id());
        let called = |part: &Part| matches!(part, Part::Called(..) | Part::Finished);
        let bare = talk.tools.is_empty() && talk.parts.iter().any(called);
        let format = if bare && habits.no_past { Format::Json } else { self.format(config, &model.id()) };
        if !model.online {
            return (format, super::ollama::chat_request(config, model, talk, format));
        }
        (format, online::chat_request(model, talk, format, habits))
    }

    fn post(&self, model: &Model, body: &Value) -> RequestBuilder {
        let path = if model.online { "/chat/completions" } else { "/api/chat" };
        let request = self.client(&model.base).post(format!("{}{path}", model.base));
        let request = if model.online { request.bearer_auth(&model.key) } else { request };
        request.header("Content-Type", "application/json").body(body.to_string())
    }

    async fn ask(
        &self, config: &Config, model: &Model, talk: &Talk, check: bool, words: &mpsc::Sender<String>,
    ) -> Res<(Decision, Effort)> {
        let begin = Instant::now();
        let (mut stream, mut line) = self.open(config, model, talk).await?;
        let format = stream.format;
        let mut effort = Effort { model: model.name.clone(), json: format == Format::Json, ..Default::default() };
        let since = |begin: Instant| begin.elapsed().as_millis() as u64;
        let (mut collector, mut reader) = (Collector::default(), Reader::new(format));
        let mut held = String::new();
        while let Some(text) = line {
            let piece = collector.read(&text, model.online)?;
            if effort.first == 0 && (!piece.is_empty() || !collector.calls.is_empty()) {
                effort.first = since(begin);
            }
            // A service that echoes the credential is not trusted with an
            // answer.
            if !model.key.is_empty() && collector.content.contains(&model.key) {
                return service("在线 AI 没有返回可用的回答。");
            }
            let spoken = reader.read(&piece);
            if check {
                held.push_str(&spoken);
                // In JSON it is either words or calls.
                let talks = is_answer(&held) || format == Format::Json && super::has_words(&held);
                if talks && collector.calls.is_empty() {
                    // Dropping the answer also ends it for the service.
                    effort.all = since(begin);
                    return Ok((Decision::Began, effort));
                }
            } else if !spoken.is_empty() {
                // Nobody listening is fine; the message is still complete.
                let _ = words.send(spoken).await;
            }
            line = timeout(NEXT, stream.line(model.online)).await.map_err(|_| broken(model.online))??;
        }
        (effort.all, effort.usage) = (since(begin), collector.usage.take());
        if collector.withheld {
            return service("模型服务拒绝回答这个问题。");
        }
        if !collector.finished && collector.content.is_empty() && collector.calls.is_empty() {
            return Err(broken(model.online));
        }
        let decision = match talk.decide(format, &collector.content, &collector.calls, &collector.reasoning) {
            Decision::Say(_) if check => Decision::Began,
            decision => decision,
        };
        Ok((decision, effort))
    }

    /// Send the request, leave out what the service does not know, and wait for
    /// the first line of the answer.
    async fn open(&self, config: &Config, model: &Model, talk: &Talk) -> Res<(Stream, Option<Vec<u8>>)> {
        let mut busy = AGAIN.iter();
        let mut silent = false;
        loop {
            let habits = self.habit(&model.id());
            let (format, mut body) = self.question(config, model, talk);
            if model.online && self.counts.load(Ordering::Relaxed) && !habits.no_usage {
                body["stream_options"] = json!({"include_usage": true});
            }
            let request = self.post(model, &body);
            let hurried = model.online && !silent && !habits.no_haste;
            let begin = tokio::time::Instant::now();
            let until = begin
                + if hurried {
                    SOON
                } else if model.online {
                    FIRST
                } else {
                    LOADING
                };
            let response = match timeout_at(until, request.send()).await {
                Ok(Ok(response)) => response,
                Err(_) if hurried => {
                    silent = true;
                    continue;
                }
                failed => {
                    let refused = matches!(&failed, Ok(Err(e)) if e.is_connect());
                    match busy.next().filter(|_| refused && model.online) {
                        Some(rest) => tokio::time::sleep(*rest).await,
                        None => return Err(broken(model.online)),
                    }
                    continue;
                }
            };
            let status = response.status().as_u16();
            match status {
                200 => {
                    let mut stream = Stream::new(response, format);
                    match timeout_at(until, stream.line(model.online)).await {
                        Ok(line) => {
                            if silent && begin.elapsed() > SOON {
                                self.learn(model, |h| h.no_haste = true);
                            }
                            return Ok((stream, line?));
                        }
                        Err(_) if hurried => silent = true,
                        Err(_) => return Err(broken(model.online)),
                    }
                }
                429 | 502..=504 => match busy.next().filter(|_| model.online) {
                    Some(rest) => tokio::time::sleep(*rest).await,
                    None => return Err(refusal(model.online, status)),
                },
                400 | 404 | 422 | 500 | 501 => {
                    let raw = crate::http::body(response, 64 * 1024).await.unwrap_or_default();
                    let reason = String::from_utf8_lossy(&raw).to_lowercase();
                    let native = format == Format::Native && config.call_format == "auto" && !talk.tools.is_empty();
                    let about = |words: &[&str]| words.iter().any(|word| reason.contains(word));
                    if native && about(&["tool", "function call"]) {
                        log::info!("当前对话模型不支持调用工具，改用 JSON 格式。");
                        self.learn(model, |h| h.no_calls = true);
                    } else if talk.tools.is_empty() && format == Format::Native && !habits.no_past && about(&["tool"]) {
                        self.learn(model, |h| h.no_past = true);
                    } else if !model.online || status == 404 || status >= 500 {
                        return Err(refusal(model.online, status));
                    } else if body.get("stream_options").is_some() && !habits.no_usage {
                        self.learn(model, |h| h.no_usage = true);
                    } else if body.get("response_format").is_some() && about(&["response_format", "json"]) {
                        self.learn(model, |h| h.no_json = true);
                    } else if (body.get("thinking").is_some() || body.get("enable_thinking").is_some())
                        && !habits.no_extras
                    {
                        self.learn(model, |h| h.no_extras = true);
                    } else {
                        return Err(refusal(model.online, status));
                    }
                }
                _ => return Err(refusal(model.online, status)),
            }
        }
    }

    /// Find out in which way a model calls tools, with one that does nothing.
    /// `None` if it does not do it in either way.
    pub async fn try_calls(&self, config: &Config, model: &Model) -> Res<Option<Format>> {
        let test = super::talk::Offer {
            name: "press_test_key".into(),
            about: "按测试键，没有任何作用。".into(),
            parameters: json!({"type": "object", "properties": {"times": {"type": "integer", "description": "按几次"}},
                "required": ["times"], "additionalProperties": false}),
            changes: true,
        };
        let talk = Talk {
            rules: "你可以调用工具。".into(),
            parts: vec![Part::User(String::new(), "请按两次测试键。".into())],
            tools: vec![test],
            ..Default::default()
        };
        // Nobody listens.
        let (words, _) = mpsc::channel(1);
        let mut problem = None;
        for format in [Format::Native, Format::Json] {
            let mut config = config.clone();
            config.call_format = if format == Format::Json { "json" } else { "native" }.into();
            let answer = timeout(LOADING, self.ask(&config, model, &talk, false, &words)).await;
            let twice = |c: &super::talk::Call| c.arguments.as_ref().is_some_and(|a| a.get("times") == Some(&json!(2)));
            match answer.unwrap_or_else(|_| Err(broken(model.online))) {
                Ok((Decision::Act { calls, .. }, _)) if calls.iter().any(twice) => {
                    self.learn(model, |habits| habits.no_calls = format == Format::Json);
                    return Ok(Some(format));
                }
                Ok(_) => {}
                Err(e) => problem = Some(e),
            }
        }
        problem.map_or(Ok(None), Err)
    }

    /// Identifies the model, for `Config::json_for`.
    pub fn chat_id(&self, config: &Config) -> String {
        let online = config.online_chat();
        let base = if online { &config.online_base_url } else { &config.ollama_url };
        format!("{base} {}", config.model(Role::Chat))
    }
}

/// Cuts a growing text into sentences that are worth speaking on their own.
#[derive(Default)]
pub struct Sentences {
    buffer: String,
    given: usize,
}

/// Shorter pieces sound chopped and cost a request each.
const SHORT: usize = 8;
const LONG: usize = 60;

impl Sentences {
    pub fn push(&mut self, text: &str) -> Vec<String> {
        self.buffer.push_str(text);
        self.cut(false)
    }

    /// Everything that is left.
    pub fn finish(&mut self) -> Vec<String> {
        self.cut(true)
    }

    fn cut(&mut self, all: bool) -> Vec<String> {
        let mut out = Vec::new();
        while let Some(end) = self.boundary() {
            let rest = self.buffer.split_off(end);
            out.push(std::mem::replace(&mut self.buffer, rest));
        }
        if all && !self.buffer.is_empty() {
            out.push(std::mem::take(&mut self.buffer));
        }
        let out: Vec<String> = out.iter().map(|s| tidy(s)).filter(|s| !s.is_empty()).collect();
        self.given += out.len();
        out
    }

    /// Where the next sentence ends, once that is certain.
    fn boundary(&self) -> Option<usize> {
        let mut count = 0;
        let mut comma = None;
        let mut stopped = false;
        let mut chars = self.buffer.char_indices().peekable();
        while let Some((at, c)) = chars.next() {
            count += !is_mark(c) as usize;
            let next = chars.peek().map(|(_, c)| *c);
            let end = at + c.len_utf8();
            let closes = |c: char| matches!(c, '”' | '’' | '」' | '』' | '）' | '》' | '。' | '！' | '？' | '…');
            stopped = match c {
                '。' | '！' | '？' | '；' | '\n' | '…' => true,
                // “3.5” and “U.S.” go on; a sentence is followed by a space.
                '.' | '!' | '?' | ';' => next.is_some_and(char::is_whitespace),
                // Closing quotes belong to the sentence they end.
                _ => stopped && closes(c),
            };
            if stopped && count >= SHORT && next.is_some_and(|n| !closes(n)) {
                return Some(end);
            }
            if matches!(c, '，' | '、' | '：') && count >= SHORT {
                comma = Some(end);
            }
            // The first words should be heard soon, and very long sentences
            // are taken in two breaths.
            let patience = if self.given == 0 { LONG / 2 } else { LONG };
            if count >= patience
                && let Some(end) = comma
            {
                return Some(end);
            }
        }
        None
    }
}

/// Markdown that would be read out or shown literally, and little pictures
/// that no voice can say and no screen has.
fn is_mark(c: char) -> bool {
    matches!(c, '*' | '#' | '`' | '\u{200d}' | '\u{20e3}' | '\u{fe0f}')
        || matches!(c, '\u{2600}'..='\u{27bf}' | '\u{2b00}'..='\u{2bff}' | '\u{1f000}'..='\u{1faff}')
}

/// The text without marks and pictures.
pub fn plain(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    for c in text.chars().filter(|c| !is_mark(*c)) {
        // “祝你快乐 🎄。” leaves no space behind.
        if matches!(c, '。' | '，' | '！' | '？' | '；' | '：') {
            plain.truncate(plain.trim_end_matches(' ').len());
        }
        plain.push(c);
    }
    plain
}

/// Remove Markdown marks, surrounding space and lines without any words.
fn tidy(text: &str) -> String {
    let plain = plain(text);
    let lines: Vec<&str> = plain.lines().map(str::trim).filter(|l| l.chars().any(char::is_alphanumeric)).collect();
    lines.join("\n")
}

/// Put sentences back together for the panel.
pub fn join(text: &mut String, sentence: &str) {
    if let (Some(last), Some(first)) = (text.chars().last(), sentence.chars().next()) {
        if last.is_alphanumeric() {
            text.push('\n');
        } else if last.is_ascii() && first.is_ascii() {
            text.push(' ');
        }
    }
    text.push_str(sentence);
}

/// Cut a finished answer the same way.
pub fn sentences(text: &str) -> Vec<String> {
    if chars(text) <= LONG / 2 {
        return vec![text.trim().to_string()].into_iter().filter(|s| !s.is_empty()).collect();
    }
    let mut cutter = Sentences::default();
    let mut out = cutter.push(text);
    out.extend(cutter.finish());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(parts: &[&str]) -> Vec<String> {
        let mut cutter = Sentences::default();
        let mut out: Vec<String> = parts.iter().flat_map(|p| cutter.push(p)).collect();
        out.extend(cutter.finish());
        out
    }

    #[test]
    fn sentences_are_cut_once_complete() {
        assert_eq!(
            feed(&["今天上海多云，", "气温十八度。", "出门记得", "带伞。"]),
            ["今天上海多云，气温十八度。", "出门记得带伞。"]
        );
        assert_eq!(feed(&["好。", "没问题，我来帮你查。再见"]), ["好。没问题，我来帮你查。", "再见"]);
        assert_eq!(feed(&["圆周率约为3.14159，这是常识。对吧？"]), ["圆周率约为3.14159，这是常识。", "对吧？"]);
        assert_eq!(feed(&["他说：“今天真的很开心。”然后走了。"]), ["他说：“今天真的很开心。”", "然后走了。"]);
        assert_eq!(
            feed(&["This is version 1.2 of it. It works well."]),
            ["This is version 1.2 of it.", "It works well."]
        );
    }

    #[test]
    fn marks_and_pictures_are_left_out() {
        assert_eq!(feed(&["**答案**是四十二，", "没有错。"]), ["答案是四十二，没有错。"]);
        assert_eq!(feed(&["# 标题\n\n---\n内容"]), ["标题", "内容"]);
        assert_eq!(feed(&["晚安，做个好梦 🌙。祝你圣诞快乐 🎄！❤️"]), ["晚安，做个好梦。", "祝你圣诞快乐！"]);
    }

    #[test]
    fn sentences_join_like_the_original() {
        let whole = |parts: &[&str]| {
            parts.iter().fold(String::new(), |mut text, part| {
                join(&mut text, part);
                text
            })
        };
        assert_eq!(whole(&["今天多云。", "记得带伞。"]), "今天多云。记得带伞。");
        assert_eq!(whole(&["It is late.", "Good night."]), "It is late. Good night.");
        assert_eq!(whole(&["标题", "内容"]), "标题\n内容");
    }

    #[test]
    fn the_first_long_sentence_starts_early() {
        let long = "这是一个很长很长的开头句子，它在前面有一个逗号，后面还有许多许多许多许多许多许多文字没有写完";
        let mut cutter = Sentences::default();
        let first = cutter.push(long);
        assert!(first.len() == 1 && first[0].ends_with('，'), "{first:?}");
    }

    #[test]
    fn finished_answers() {
        assert_eq!(sentences("短回答。"), ["短回答。"]);
        assert_eq!(sentences("  "), Vec::<String>::new());
        let long = "第一句话说明了情况。第二句话给出了更多的细节和解释。第三句话是最后的总结与建议。";
        assert_eq!(sentences(long).concat(), long);
        assert_eq!(sentences(long).len(), 3);
    }

    #[test]
    fn an_announcement_is_no_answer() {
        for words in ["", "好的", "好的，正在为您查询上海天气。", "先把屏幕切到行情页，并定位到比特币。\n"]
        {
            assert!(!is_answer(words), "{words}");
        }
        for words in [
            "不客气。有需要",
            "因为阳光进入大气层后，遇到空气分子会发生散射，而波长较短的蓝光散射得最厉害，所以天空看上去",
        ] {
            assert!(is_answer(words), "{words}");
        }
    }

    #[test]
    fn calls_arrive_in_pieces() {
        let mut c = Collector::default();
        c.add(&json!({"tool_calls": [{"index": 0, "id": "c1", "function": {"name": "get", "arguments": "{\"a\""}}]}));
        c.add(&json!({"tool_calls": [{"index": 0, "function": {"arguments": ":1}"}}], "reasoning_content": "r"}));
        assert_eq!((c.calls.len(), c.reasoning.as_str()), (1, "r"));
        assert_eq!(c.calls[0]["function"], json!({"name": "get", "arguments": "{\"a\":1}"}));
        let mut c = Collector::default();
        let whole = json!({"content": "hi", "tool_calls": [{"function": {"name": "x", "arguments": {}}}]});
        assert_eq!((c.add(&whole).as_str(), c.calls.len()), ("hi", 1));
    }

    #[test]
    fn events_of_both_kinds_of_services_are_read() {
        let mut c = Collector::default();
        for line in [
            &b"data: {\"choices\":[{\"delta\":{\"content\":\"\xe5\xa5\xbd\"}}]}"[..],
            b"data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":7}}",
            b"data: [DONE]",
        ] {
            c.read(line, true).unwrap();
        }
        assert_eq!(
            (c.content.as_str(), c.finished, c.withheld, &c.usage["prompt_tokens"]),
            ("好", true, false, &json!(7))
        );
        assert!(c.read(b"data: {\"error\":{\"message\":\"x\"}}", true).is_err());
        c.read(b"data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"content_filter\"}]}", true).unwrap();
        assert!(c.withheld);
        let mut c = Collector::default();
        c.read(b"{\"message\":{\"content\":\"a\"},\"done\":false}", false).unwrap();
        c.read(b"{\"message\":{\"content\":\"b\"},\"done\":true,\"prompt_eval_count\":3}", false).unwrap();
        assert_eq!((c.content.as_str(), c.finished, &c.usage["prompt_tokens"]), ("ab", true, &json!(3)));
    }
}
