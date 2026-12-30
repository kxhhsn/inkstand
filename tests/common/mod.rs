//! Stand-ins for the services the application talks to, and a running
//! application with its own empty data folder and no sound.
#![allow(dead_code)]

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::{Body, Bytes, to_bytes};
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use inkstand::app::App;
use inkstand::audio::Audio;
use inkstand::core::Core;
use inkstand::http::Http;
use inkstand::paths::Paths;
use inkstand::remote::Signal;
use inkstand::remote::atvv::Event;
use parking_lot::Mutex;
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;

/// One request a mock service received.
#[derive(Clone, Debug)]
pub struct Asked {
    pub path: String,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
    pub at: Instant,
}

impl Asked {
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }
    pub fn key(&self) -> &str {
        self.headers.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or("")
    }
}

#[derive(Default)]
struct Script {
    transcript: String,
    replies: VecDeque<Value>,
    asked: Vec<Asked>,
    /// What the language model got to read before there was a question.
    ahead: Vec<Asked>,
    /// It wants the user to have the last word.
    strict: bool,
    broken: Vec<&'static str>,
    quotes: Value,
    delay: Duration,
    speech: usize,
    /// The language model answers that it cannot use tools.
    no_tools: bool,
    /// It does not accept earlier calls in a question without tools.
    no_past: bool,
    /// So often it says that it is busy.
    busy: usize,
    /// So often it accepts a question and then sends nothing but empty lines.
    silent: usize,
    /// The account of the online services is empty.
    poor: bool,
}

/// A second of something that is loud enough to be speech.
pub fn speech() -> Vec<u8> {
    (0..16_000).flat_map(|i: i32| (if i / 40 % 2 == 0 { 4000i16 } else { -4000 }).to_le_bytes()).collect()
}

/// Speaks the APIs of Ollama, of OpenAI and of the quote service.
#[derive(Clone, Default)]
pub struct Mock(Arc<Mutex<Script>>);

impl Mock {
    pub async fn start(&self) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let app = Router::new().fallback(answer).with_state(self.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{address}")
    }
    /// What the recognition service will understand.
    pub fn hear(&self, text: &str) {
        self.0.lock().transcript = text.into();
    }
    /// Next answer of the language model.
    pub fn reply(&self, text: &str) {
        self.reply_with(json!({"content": text}));
    }
    pub fn reply_with(&self, message: Value) {
        self.0.lock().replies.push_back(message);
    }
    /// The same words twice, because a model that begins to talk before it has
    /// used any tool has to decide once more.
    pub fn talk(&self, text: &str) {
        self.reply(text);
        self.reply(text);
    }
    /// One step of the model. With `finished` it finds that nothing is left
    /// when it is asked again.
    pub fn step(&self, calls: &[(&str, Value)], finished: bool) {
        let call = |(name, arguments): &(&str, Value)| json!({"function": {"name": name, "arguments": arguments}});
        let send = |calls: &[(&str, Value)]| {
            self.reply_with(json!({"content": "", "tool_calls": calls.iter().map(call).collect::<Vec<_>>()}));
        };
        if !calls.is_empty() {
            send(calls);
        }
        if finished {
            send(&[("finish", json!({}))]);
        }
    }
    /// A step with a single call.
    pub fn call(&self, name: &str, arguments: Value) {
        self.step(&[(name, arguments)], false);
    }
    /// The same if there is nothing more to do.
    pub fn act(&self, name: &str, arguments: Value) {
        self.step(&[(name, arguments)], true);
    }
    pub fn break_path(&self, path: &'static str) {
        self.0.lock().broken.push(path);
    }
    pub fn refuse_tools(&self) {
        self.0.lock().no_tools = true;
    }
    pub fn refuse_past_calls(&self) {
        self.0.lock().no_past = true;
    }
    pub fn be_busy(&self, times: usize) {
        self.0.lock().busy = times;
    }
    pub fn be_silent(&self, times: usize) {
        self.0.lock().silent = times;
    }
    pub fn be_poor(&self) {
        self.0.lock().poor = true;
    }
    pub fn be_strict(&self) {
        self.0.lock().strict = true;
    }
    pub fn repair(&self) {
        self.0.lock().broken.clear();
    }
    pub fn quotes(&self, quotes: Value) {
        self.0.lock().quotes = quotes;
    }
    /// Time between two words of a streamed answer.
    pub fn slow(&self, delay: Duration) {
        self.0.lock().delay = delay;
    }
    /// Milliseconds of sound per synthesised character.
    pub fn speech(&self, milliseconds: usize) {
        self.0.lock().speech = milliseconds;
    }
    pub fn asked(&self, path: &str) -> Vec<Asked> {
        self.0.lock().asked.iter().filter(|a| a.path == path).cloned().collect()
    }
    /// What the language model got to read before there was a question.
    pub fn ahead(&self) -> Vec<Asked> {
        self.0.lock().ahead.clone()
    }
    pub fn forget(&self) {
        let mut s = self.0.lock();
        s.asked.clear();
        s.ahead.clear();
        s.replies.clear();
    }
    pub fn unused_replies(&self) -> usize {
        self.0.lock().replies.len()
    }
    /// What the language model was asked, one list of messages for each time.
    pub fn chats(&self) -> Vec<Vec<Value>> {
        let s = self.0.lock();
        let asked = s.asked.iter().filter(|a| matches!(a.path.as_str(), "/api/chat" | "/v1/chat/completions"));
        asked.map(|a| a.json()["messages"].as_array().cloned().unwrap_or_default()).collect()
    }
    /// What it got to read about its last calls.
    pub fn results(&self) -> Vec<Value> {
        let last = self.chats().pop().unwrap_or_default();
        let step = last.iter().rposition(|m| m["tool_calls"].is_array()).unwrap_or(last.len());
        let results = last[step..].iter().filter(|m| m["role"] == "tool");
        results.map(|m| serde_json::from_str(m["content"].as_str().unwrap()).unwrap()).collect()
    }
    /// Sentences sent to speech synthesis.
    pub fn spoken(&self) -> Vec<String> {
        self.asked("/v1/audio/speech").iter().map(|a| a.json()["input"].as_str().unwrap_or("").to_string()).collect()
    }
}

async fn answer(State(mock): State<Mock>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let path = parts.uri.path().to_string();
    let body = to_bytes(body, 32 << 20).await.unwrap().to_vec();
    let asked = Asked { path: path.clone(), headers: parts.headers, body, at: Instant::now() };
    let data = asked.json();
    if data["max_tokens"] == 1 || data["options"]["num_predict"] == 1 {
        let last = data["messages"].as_array().and_then(|m| m.last()).map(|m| m["role"].clone());
        let (delay, refused) = {
            let mut s = mock.0.lock();
            s.ahead.push(asked);
            (s.delay, s.strict && last != Some(json!("user")))
        };
        tokio::time::sleep(delay).await;
        let status = if refused { StatusCode::BAD_REQUEST } else { StatusCode::OK };
        return (status, json!({"choices": [{"message": {"content": "好"}}]}).to_string()).into_response();
    }
    let (transcript, broken, quotes, delay, speech, no_tools) = {
        let mut s = mock.0.lock();
        s.asked.push(asked);
        (s.transcript.clone(), s.broken.contains(&path.as_str()), s.quotes.clone(), s.delay, s.speech, s.no_tools)
    };
    if broken {
        return (StatusCode::INTERNAL_SERVER_ERROR, "broken").into_response();
    }
    if path.starts_with("/v1/") && mock.0.lock().poor {
        let error = json!({"error": {"code": "402", "message": "Insufficient account balance"}});
        return (StatusCode::PAYMENT_REQUIRED, error.to_string()).into_response();
    }
    if data["messages"].is_array() {
        let mut s = mock.0.lock();
        if s.busy > 0 {
            s.busy -= 1;
            return (StatusCode::TOO_MANY_REQUESTS, "slow down").into_response();
        }
        if s.silent > 0 {
            s.silent -= 1;
            return stream("text/event-stream", vec!["\n".into(); 60], Duration::from_secs(1));
        }
        let called = data["messages"].as_array().unwrap().iter().any(|m| m["role"] == "tool");
        if s.no_past && called && data["tools"].is_null() {
            let error = json!({"error": {"message": "Requests which have tool results must define tools."}});
            return (StatusCode::BAD_REQUEST, error.to_string()).into_response();
        }
    }
    if no_tools && !data["tools"].is_null() {
        let error = json!({"error": "registry.ollama.ai/library/small does not support tools"});
        return (StatusCode::BAD_REQUEST, error.to_string()).into_response();
    }
    let next = || mock.0.lock().replies.pop_front().unwrap_or(json!({"content": "没有准备回答"}));
    let json = |value: Value| ([("content-type", "application/json")], value.to_string()).into_response();
    match path.as_str() {
        "/v1/audio/transcriptions" => json(json!({"text": transcript})),
        "/v1/audio/speech" => {
            let characters = data["input"].as_str().unwrap_or("").chars().count();
            let sample = |i: usize| [4000i16, -4000][i / 60 % 2].to_le_bytes();
            let pcm: Vec<u8> = (0..characters * speech.max(20) * 24).flat_map(sample).collect();
            ([("content-type", "audio/pcm")], pcm).into_response()
        }
        "/api/ps" => json(json!({"models": [{"name": "small", "size": 3u64 << 30}]})),
        "/api/tags" => json(json!({"models": [{"name": "b", "capabilities": ["completion", "audio"]}, {"name": "A"}]})),
        "/api/show" => json(json!({"voices": ["default", "female-chinese"]})),
        "/api/generate" => json(json!({"done": true, "done_reason": "load"})),
        "/api/v1/quotes" if quotes.is_null() => StatusCode::BAD_GATEWAY.into_response(),
        "/api/v1/quotes" => json(json!({"quotes": quotes})),
        "/api/chat" => {
            let message = next();
            if data["stream"] != true {
                return json(json!({"message": message, "done": true}));
            }
            let mut lines: Vec<Value> =
                words(&message).into_iter().map(|w| json!({"message": {"content": w}})).collect();
            if !message["tool_calls"].is_null() {
                lines.push(json!({"message": {"content": "", "tool_calls": message["tool_calls"]}}));
            }
            lines.push(json!({"message": {"content": ""}, "done": true, "prompt_eval_count": 900, "eval_count": 9}));
            stream("application/x-ndjson", lines.into_iter().map(|l| format!("{l}\n")).collect(), delay)
        }
        "/v1/chat/completions" => {
            let message = next();
            if data["stream"] != true {
                return json(json!({"choices": [{"message": message}]}));
            }
            let mut deltas: Vec<Value> = words(&message).into_iter().map(|w| json!({"content": w})).collect();
            if let Some(thought) = message["reasoning_content"].as_str() {
                deltas.insert(0, json!({"reasoning_content": thought}));
            }
            for (i, call) in message["tool_calls"].as_array().into_iter().flatten().enumerate() {
                // Arguments arrive as pieces of a string.
                let arguments = call["function"]["arguments"].to_string();
                let cut = arguments.len() / 2;
                deltas.push(json!({"tool_calls": [{"index": i, "id": call["id"], "type": "function",
                    "function": {"name": call["function"]["name"], "arguments": ""}}]}));
                for part in [&arguments[..cut], &arguments[cut..]] {
                    deltas.push(json!({"tool_calls": [{"index": i, "function": {"arguments": part}}]}));
                }
            }
            let mut events: Vec<String> =
                deltas.into_iter().map(|d| format!("data: {}\n\n", json!({"choices": [{"delta": d}]}))).collect();
            events.push("data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n".into());
            if data["stream_options"]["include_usage"] == true {
                let usage = json!({"choices": [], "usage": {"prompt_tokens": 900, "completion_tokens": 9}});
                events.push(format!("data: {usage}\n\n"));
            }
            events.push("data: [DONE]\n\n".into());
            stream("text/event-stream", events, delay)
        }
        "/switch" => json(json!({"done": true})),
        "/echo" => {
            json(json!({"body": String::from_utf8_lossy(&mock.0.lock().asked.last().unwrap().body).into_owned(),
            "list": [{"name": "甲", "value": 21.5}], "text": "收到"}))
        }
        "/page" => ([("content-type", "text/html")], "<html>x</html>").into_response(),
        "/v1/models" => json(json!({"data": [{"id": "gpt-b"}, {"id": "Gpt-a"}]})),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

fn words(message: &Value) -> Vec<String> {
    let text: Vec<char> = message["content"].as_str().unwrap_or("").chars().collect();
    text.chunks(3).map(|c| c.iter().collect()).collect()
}

fn stream(kind: &'static str, parts: Vec<String>, delay: Duration) -> Response {
    let (sender, receiver) = tokio::sync::mpsc::channel::<Result<Bytes, std::io::Error>>(1);
    tokio::spawn(async move {
        for part in parts {
            if sender.send(Ok(part.into())).await.is_err() {
                return;
            }
            tokio::time::sleep(delay).await;
        }
    });
    let body = futures_util::stream::unfold(receiver, |mut r| async move { r.recv().await.map(|v| (v, r)) });
    Response::builder().header("content-type", kind).body(Body::from_stream(body)).unwrap()
}

pub const REMOTE: &str = "AA:BB:CC:DD:EE:FF";

pub struct Bench {
    pub app: Arc<App>,
    pub core: Arc<Core>,
    pub mock: Mock,
    pub url: String,
    pub dir: TempDir,
    pub requests: tokio::sync::mpsc::UnboundedReceiver<inkstand::desktop::Request>,
}

impl Bench {
    /// A running application whose services are all replaced by one mock.
    pub async fn new(config: Value) -> Self {
        Self::build(config, Audio::silent(200.0)).await
    }

    /// One whose music takes as long as it does for a listener.
    pub async fn in_real_time(config: Value) -> Self {
        Self::build(config, Audio::silent(1.0)).await
    }

    /// One that uses the speakers of this computer.
    pub async fn with_sound(config: Value) -> Self {
        Self::build(config, Audio::default()).await
    }

    /// One on a computer without a desktop, which others reach over the network.
    pub async fn on_a_server(config: Value) -> Self {
        Self::start(config, Audio::silent(200.0), true).await
    }

    async fn build(config: Value, audio: Audio) -> Self {
        Self::start(config, audio, false).await
    }

    async fn start(config: Value, audio: Audio, server: bool) -> Self {
        let mock = Mock::default();
        let url = mock.start().await;
        let dir = tempfile::tempdir().unwrap();
        let music = dir.path().join("music");
        std::fs::create_dir(&music).unwrap();
        let paths = Paths::new(Some(dir.path().join("data")));
        let (app, requests) = App::new(paths, Http::offline(), audio, server);
        let core = app.core.clone();
        // No prices from the internet in tests.
        let mut settings = json!({"quotes": [], "ollama_url": url, "asset_url": url, "music_dir": music});
        let online = format!("{url}/v1");
        for field in ["online_base_url", "online_asr_base_url", "online_tts_base_url"] {
            settings[field] = json!(online);
        }
        for (field, name) in [
            ("text_model", "talker"),
            ("local_asr_model", "listener"),
            ("local_tts_model", "speaker"),
            ("local_voice", "female-chinese"),
            ("online_model", "gpt-b"),
            ("online_asr_model", "whisper-1"),
            ("online_tts_model", "tts-1"),
            ("online_voice", "alloy"),
        ] {
            settings[field] = json!(name);
        }
        settings.as_object_mut().unwrap().extend(config.as_object().unwrap().clone());
        core.set_config(&settings).unwrap();
        core.set_app(core.app().merge(&json!({"lan": true})).unwrap());
        Self { app, core, mock, url, dir, requests }
    }

    /// Say something and wait until the answer has been spoken. Returns every
    /// picture of the conversation.
    pub async fn say(&self, text: &str) -> Vec<(String, String, String)> {
        self.mock.hear(text);
        self.core.on_signal(REMOTE, Signal::Voice(Event::Started));
        self.core.on_signal(REMOTE, Signal::Voice(Event::Complete(speech())));
        self.watch().await
    }

    /// Let the model use one tool, and return what the program reports.
    pub async fn act(&self, tool: &str, arguments: Value) -> String {
        self.mock.act(tool, arguments);
        last_reply(&self.say("照做").await).to_string()
    }

    /// The same for something that does not succeed. Returns what the model
    /// gets to read about that.
    pub async fn fail(&self, tool: &str, arguments: Value) -> Value {
        self.mock.act(tool, arguments);
        self.mock.reply("没有成功。");
        assert_eq!(last_reply(&self.say("照做").await), "没有成功。");
        self.mock.results()[0].clone()
    }

    pub async fn watch(&self) -> Vec<(String, String, String)> {
        let mut versions = self.core.versions();
        let mut seen: Vec<(String, String, String)> = Vec::new();
        let end = Instant::now() + Duration::from_secs(20);
        while let Some(o) = self.core.conversation() {
            let now = (o.title.to_string(), o.user, o.reply);
            if seen.last() != Some(&now) {
                seen.push(now);
            }
            assert!(Instant::now() < end, "conversation does not end: {seen:?}");
            let _ = tokio::time::timeout(Duration::from_millis(50), versions.changed()).await;
        }
        seen
    }

    /// Ask the control page's API.
    pub async fn api(&self, method: &str, path: &str, body: Value) -> (StatusCode, Value) {
        let (status, _, body) = self.request(method, path, body, "127.0.0.1", &[]).await;
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    pub async fn request(
        &self, method: &str, path: &str, body: Value, peer: &str, headers: &[(&str, &str)],
    ) -> (StatusCode, HeaderMap, Vec<u8>) {
        let mut request = Request::builder().method(method).uri(path).header("host", "127.0.0.1:8765");
        for (name, value) in headers {
            request
                .headers_mut()
                .unwrap()
                .insert(axum::http::HeaderName::from_bytes(name.as_bytes()).unwrap(), value.parse().unwrap());
        }
        let content = if body.is_null() { Body::empty() } else { Body::from(body.to_string()) };
        if !body.is_null() && !headers.iter().any(|(n, _)| *n == "content-type") {
            request = request.header("content-type", "application/json");
        }
        let mut request = request.body(content).unwrap();
        request.extensions_mut().insert(ConnectInfo(SocketAddr::new(peer.parse().unwrap(), 50000)));
        let response = inkstand::server::router(self.app.clone()).oneshot(request).await.unwrap();
        let (parts, body) = response.into_parts();
        (parts.status, parts.headers, to_bytes(body, 32 << 20).await.unwrap().to_vec())
    }
}

/// The time is part of the pictures. A test that compares an earlier one with
/// a later one must not meet the change of the minute.
pub async fn within_a_minute(seconds: u64) {
    let left = 60 - inkstand::localtime::now().second().clamp(0, 59) as u64;
    if left < seconds {
        tokio::time::sleep(Duration::from_secs(left + 1)).await;
    }
}

/// The last picture's answer without repeated line breaks.
pub fn last_reply(seen: &[(String, String, String)]) -> &str {
    seen.last().map_or("", |s| s.2.as_str())
}
