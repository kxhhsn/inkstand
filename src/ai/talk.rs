//! A conversation with a model, written down without regard to the service
//! that will read it.
//!
//! In every step a model either calls tools or talks. Services want that in
//! one of two ways: with the calls their interface knows, or as JSON in the
//! text for models without such calls. Both become the same [`Decision`], so
//! nothing else in the program depends on a service.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value, json};

use super::{after_thinking, has_words};
use crate::prompts::{self, Hint, safe};
use crate::util::chars;

/// Not a tool: with it a model says that there is nothing more to do or to say.
pub const FINISH: &str = "finish";
const MAX_ARGUMENTS: usize = 16_384;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// Calls as the interface of the service knows them.
    Native,
    /// One JSON object in the text.
    Json,
}

/// A tool as models see it.
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub name: String,
    pub about: String,
    pub parameters: Value,
    /// It changes something, others only look something up.
    pub changes: bool,
}

/// A call of a tool. Without arguments nobody could read them.
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub tool: String,
    pub arguments: Option<Map<String, Value>>,
}

impl Call {
    pub fn new(tool: &str, arguments: Value) -> Self {
        Self { tool: tool.into(), arguments: arguments.as_object().cloned() }
    }

    fn given(&self) -> Value {
        Value::Object(self.arguments.clone().unwrap_or_default())
    }

    /// Characters it takes about.
    pub fn size(&self) -> usize {
        chars(&self.tool) + chars(&self.given().to_string())
    }
}

/// One part of a conversation.
#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    /// What the program knew at that moment, and the words of the user.
    User(String, String),
    /// Words of the assistant.
    Said(String),
    /// Calls with what came of them, and the thoughts some services want back.
    Called(Vec<(Call, String)>, String),
    /// A remark of the program.
    Hint(Hint),
    /// There was nothing to add to what the program had told the user.
    Finished,
}

/// A server reads all of it before it answers, but goes on from where it was
/// if the beginning is still the same. So whatever changes stands at the end,
/// and what was sent once stays as it is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Talk {
    /// The same in every question.
    pub rules: String,
    /// What the user wanted to be remembered.
    pub facts: String,
    pub parts: Vec<Part>,
    pub tools: Vec<Offer>,
    /// Only words count from now on. The tools stay, or else everything would
    /// have to be read once more.
    pub closed: bool,
}

/// What a model wants to do next.
#[derive(Clone, Debug, PartialEq)]
pub enum Decision {
    /// Use tools.
    Act {
        calls: Vec<Call>,
        reasoning: String,
    },
    Say(String),
    /// Everything is done and said.
    Finish,
    /// It began to answer although nothing was done yet, and was stopped.
    Began,
    /// It wrote something that is neither.
    Unclear,
}

impl Talk {
    /// Everything as the messages of a chat. Services want the arguments of a
    /// call as text, Ollama as an object.
    pub fn messages(&self, format: Format, online: bool) -> Vec<Value> {
        // Without tools a model may simply write.
        let object = format == Format::Json && !self.tools.is_empty();
        let mut out = vec![json!({"role": "system", "content": self.system(format)})];
        // Those a remark is about.
        let mut words = "";
        for (at, part) in self.parts.iter().enumerate() {
            match part {
                Part::User(moment, said) => {
                    words = said;
                    user(&mut out, &if moment.is_empty() { said.clone() } else { format!("{moment}\n{said}") });
                }
                Part::Hint(hint) => user(&mut out, &hint.text(object, words)),
                Part::Said(text) => {
                    let content = if object { json!({"say": text}).to_string() } else { text.clone() };
                    out.push(json!({"role": "assistant", "content": content}));
                }
                Part::Called(calls, _) if format == Format::Json => {
                    let list: Vec<Value> =
                        calls.iter().map(|(c, _)| json!({"tool": c.tool, "args": c.given()})).collect();
                    out.push(json!({"role": "assistant", "content": json!({"calls": list}).to_string()}));
                    let results: Vec<String> = calls.iter().map(|(c, r)| format!("{}：{r}", c.tool)).collect();
                    user(&mut out, &format!("{}\n{}", prompts::RESULTS, results.join("\n")));
                }
                Part::Called(calls, reasoning) => native_calls(&mut out, at, calls, reasoning, online),
                Part::Finished if format == Format::Json => {
                    out.push(json!({"role": "assistant", "content": json!({"finish": true}).to_string()}));
                }
                Part::Finished => {
                    let end = [(Call::new(FINISH, json!({})), json!({"ok": true}).to_string())];
                    native_calls(&mut out, at, &end, "", online);
                }
            }
        }
        out
    }

    /// Whether the next step is worth a thought: it depends on what tools have
    /// just answered, or a model is about to talk although nothing was done.
    pub fn needs_thought(&self) -> bool {
        matches!(self.parts.last(), Some(Part::Called(..) | Part::Hint(Hint::Nothing)))
    }

    fn system(&self, format: Format) -> String {
        let mut text = safe(&self.rules);
        if !self.tools.is_empty() {
            text.push_str("\n\n");
            text.push_str(if format == Format::Json { prompts::JSON } else { prompts::NATIVE });
            if format == Format::Json {
                text.push_str(&self.tools.iter().map(described).collect::<Vec<_>>().join("\n"));
            }
        }
        if !self.facts.is_empty() {
            text.push_str("\n\n");
            text.push_str(&safe(&self.facts));
        }
        text
    }

    /// The tools in the form that OpenAI has introduced.
    pub fn definitions(&self) -> Vec<Value> {
        let define = |name: &str, about: &str, parameters: &Value| json!({"type": "function", "function": {"name": name, "description": about, "parameters": parameters}});
        let mut all: Vec<Value> =
            self.tools.iter().map(|t| define(&t.name, &format!("{}{}", kind(t), t.about), &t.parameters)).collect();
        if !all.is_empty() {
            let nothing = json!({"type": "object", "properties": {}, "additionalProperties": false});
            all.push(define(FINISH, prompts::FINISH, &nothing));
        }
        all
    }

    /// Understand what a model has written. `calls` are native ones.
    pub fn decide(&self, format: Format, content: &str, calls: &[Value], reasoning: &str) -> Decision {
        let text = after_thinking(content);
        let mut wanted: Vec<Call> = calls.iter().map(|call| read_call(&call["function"])).collect();
        if wanted.is_empty() {
            let object = json_object(text);
            if let Some(object) = &object {
                if let Some(list) = object.get("calls").and_then(Value::as_array).filter(|list| !list.is_empty()) {
                    wanted = list.iter().map(read_call).collect();
                } else if let Some(words) = object.get("say").and_then(Value::as_str).filter(|w| !w.trim().is_empty()) {
                    return Decision::Say(words.into());
                } else if object.get("finish") == Some(&Value::Bool(true)) {
                    return Decision::Finish;
                }
            }
            if wanted.is_empty() {
                wanted = self.written_calls(text, object.as_ref());
            }
            if wanted.is_empty() {
                // A model that ignores the form may still have an answer.
                let broken = text.starts_with(['{', '<']) || text.is_empty();
                let unclear = broken && (format == Format::Json || !text.is_empty());
                return if unclear { Decision::Unclear } else { Decision::Say(text.into()) };
            }
        }
        // Whoever does something more has not finished yet.
        wanted.retain(|call| !self.closed && call.tool != FINISH);
        match wanted.is_empty() {
            false => Decision::Act { calls: wanted, reasoning: reasoning.into() },
            // The last words may come together with the end.
            true if has_words(text) && !text.contains(['{', '<']) => Decision::Say(text.into()),
            true => Decision::Finish,
        }
    }

    /// Calls that a model has written into its text although the interface has
    /// a place for them. Read out, they would be gibberish.
    fn written_calls(&self, text: &str, object: Option<&Map<String, Value>>) -> Vec<Call> {
        let known = |call: &Call| call.tool == FINISH || self.tools.iter().any(|tool| tool.name == call.tool);
        let mut found: Vec<Call> = Vec::new();
        for tag in FUNCTION.captures_iter(text) {
            let schema = self.tools.iter().find(|tool| tool.name == tag[1]).map(|tool| &tool.parameters);
            let read = |p: regex::Captures| (p[1].to_string(), typed(schema, &p[1], p[2].trim()));
            let arguments = PARAMETER.captures_iter(&tag[2]).map(read).collect();
            found.push(Call { tool: tag[1].into(), arguments: Some(arguments) });
        }
        if found.is_empty() {
            found.extend(
                TAGGED.captures_iter(text).filter_map(|tag| json_object(&tag[1])).map(|o| read_call(&json!(o))),
            );
        }
        if found.is_empty() {
            found.extend(object.map(|object| read_call(&json!(object))));
        }
        found.retain(known);
        found
    }
}

static FUNCTION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<function=([\w-]+)>(.*?)(?:</function>|$)").expect("valid pattern"));
static PARAMETER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<parameter=([\w-]+)>(.*?)</parameter>").expect("valid pattern"));
static TAGGED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<tool_call>(.*?)(?:</tool_call>|$)").expect("valid pattern"));

/// A value from between two marks, where everything is text.
fn typed(schema: Option<&Value>, name: &str, text: &str) -> Value {
    let kind = schema.and_then(|s| s["properties"][name]["type"].as_str()).unwrap_or("string");
    let plain = || Value::String(text.into());
    if kind == "string" { plain() } else { serde_json::from_str(text).unwrap_or_else(|_| plain()) }
}

/// Add something that is not from the assistant. Some services insist that the
/// two sides take turns.
fn user(out: &mut Vec<Value>, text: &str) {
    let text = safe(text);
    if let Some(last) = out.last_mut().filter(|last| last["role"] == "user") {
        let before = last["content"].as_str().unwrap_or("").to_string();
        last["content"] = json!(format!("{before}\n\n{text}"));
    } else {
        out.push(json!({"role": "user", "content": text}));
    }
}

fn native_calls(out: &mut Vec<Value>, at: usize, calls: &[(Call, String)], reasoning: &str, online: bool) {
    // Nine letters and digits, because one service accepts nothing else.
    let id = |i: usize| format!("c{at:04}{i:04}");
    let row = |(i, (call, _)): (usize, &(Call, String))| {
        let arguments = call.given();
        if online {
            json!({"id": id(i), "type": "function",
                "function": {"name": call.tool, "arguments": arguments.to_string()}})
        } else {
            json!({"function": {"name": call.tool, "arguments": arguments}})
        }
    };
    let list: Vec<Value> = calls.iter().enumerate().map(row).collect();
    let mut step = json!({"role": "assistant", "content": "", "tool_calls": list});
    if online && !reasoning.is_empty() {
        step["reasoning_content"] = json!(reasoning);
    }
    out.push(step);
    for (i, (call, result)) in calls.iter().enumerate() {
        out.push(if online {
            json!({"role": "tool", "tool_call_id": id(i), "content": result})
        } else {
            json!({"role": "tool", "tool_name": call.tool, "content": result})
        });
    }
}

fn kind(tool: &Offer) -> &'static str {
    if tool.changes { "（操作）" } else { "（查询）" }
}

/// A tool in a line of text. Schemas of other services may be nested, so
/// whatever is not simple is given as it is.
fn described(tool: &Offer) -> String {
    let mut text = format!("- {}{}{}", tool.name, kind(tool), tool.about);
    let none = Map::new();
    let properties = tool.parameters["properties"].as_object().unwrap_or(&none);
    if properties.is_empty() {
        text.push_str(" 没有参数。");
        return text;
    }
    let required =
        |name: &str| tool.parameters["required"].as_array().is_some_and(|list| list.iter().any(|n| n == name));
    let one = |(name, about): (&String, &Value)| {
        let must = if required(name) { "（必填）" } else { "" };
        let mut line = format!("{name}{must}：{}", about["description"].as_str().unwrap_or(""));
        match about["type"].as_str() {
            Some("integer" | "number") => line.push_str("，数字"),
            Some("boolean") => line.push_str("，true 或 false"),
            Some("array") if about["items"]["type"] == "string" => line.push_str("，文字的数组"),
            Some("string") => {}
            _ => line = format!("{name}{must}：{about}"),
        }
        if let Some(options) = about["enum"].as_array() {
            let options: Vec<&str> = options.iter().filter_map(Value::as_str).collect();
            line.push_str(&format!("，可选 {}", options.join("、")));
        }
        line
    };
    text.push_str(" 参数 ");
    text.push_str(&properties.iter().map(one).collect::<Vec<_>>().join("；"));
    text
}

static FENCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^```(?:json)?\s*|\s*```$").expect("valid pattern"));

/// The JSON object in what a model has written, also inside of a code fence or
/// with a remark around it.
pub(super) fn json_object(content: &str) -> Option<Map<String, Value>> {
    let content = FENCE.replace_all(content.trim(), "");
    let (from, to) = (content.find('{')?, content.rfind('}')?);
    let object = |text: &str| serde_json::from_str::<Value>(text).ok()?.as_object().cloned();
    object(content.get(from..=to)?).or_else(|| {
        // Two of them in a row: the first one counts.
        let mut all = serde_json::Deserializer::from_str(&content[from..]).into_iter::<Value>();
        all.next()?.ok()?.as_object().cloned()
    })
}

/// A call in any of the spellings that models and services use. Arguments may
/// be an object or JSON text, and nothing at all if there are none.
fn read_call(value: &Value) -> Call {
    let inner = if value["function"].is_object() { &value["function"] } else { value };
    let first = |names: &[&str]| names.iter().map(|name| &inner[*name]).find(|v| !v.is_null()).cloned();
    let tool = first(&["tool", "name", "function"]).and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
    let arguments = match first(&["args", "arguments", "parameters"]) {
        None => Some(Map::new()),
        Some(Value::Object(map)) => Some(map),
        Some(Value::String(text)) if text.trim().is_empty() => Some(Map::new()),
        Some(Value::String(text)) => serde_json::from_str::<Value>(&text).ok().and_then(|v| v.as_object().cloned()),
        Some(_) => None,
    };
    let arguments = arguments.filter(|map| json!(map).to_string().len() <= MAX_ARGUMENTS);
    Call { tool, arguments }
}

/// Finds the words that may be spoken while a model is still writing.
pub struct Reader {
    format: Format,
    raw: String,
    /// How much of `raw` is dealt with.
    at: usize,
    state: Reading,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Reading {
    /// It is not clear yet what this will be.
    Start,
    Thoughts,
    Words,
    /// Nothing to be spoken any more.
    Over,
}

impl Reader {
    pub fn new(format: Format) -> Self {
        Self { format, raw: String::new(), at: 0, state: Reading::Start }
    }

    /// Take a piece and return the words in it.
    pub fn read(&mut self, piece: &str) -> String {
        self.raw.push_str(piece);
        let mut words = String::new();
        loop {
            let before = (self.at, self.state);
            match self.state {
                Reading::Start => self.start(),
                Reading::Thoughts => match self.raw[self.at..].find("</think>") {
                    Some(end) => (self.at, self.state) = (self.at + end + "</think>".len(), Reading::Start),
                    None => return words,
                },
                Reading::Words if self.format == Format::Json => self.quoted(&mut words),
                Reading::Words => self.plain(&mut words),
                Reading::Over => return words,
            }
            if before == (self.at, self.state) {
                return words;
            }
        }
    }

    fn start(&mut self) {
        let rest = &self.raw[self.at..];
        let text = rest.trim_start();
        let skipped = rest.len() - text.len();
        if text.is_empty() || "<think>".starts_with(text) {
            return;
        }
        if let Some(after) = text.strip_prefix("<think>") {
            (self.at, self.state) = (self.raw.len() - after.len(), Reading::Thoughts);
            return;
        }
        if text.starts_with(['{', '`', '<']) {
            // JSON, or a call in the text. Only a `say` in it is for the user.
            match say_begins(text) {
                Say::At(place) => {
                    (self.format, self.state) = (Format::Json, Reading::Words);
                    self.at += skipped + place;
                }
                Say::Never => self.state = Reading::Over,
                Say::Maybe => {}
            }
            return;
        }
        (self.format, self.state, self.at) = (Format::Native, Reading::Words, self.at + skipped);
    }

    /// Plain text, up to a call that a model writes behind it.
    fn plain(&mut self, words: &mut String) {
        let rest = &self.raw[self.at..];
        let end = rest.find('<').unwrap_or(rest.len());
        words.push_str(&rest[..end]);
        self.at += end;
        let tail = &self.raw[self.at..];
        if ["<tool_call", "<function"].iter().any(|mark| tail.starts_with(mark)) {
            self.state = Reading::Over;
        } else if !tail.is_empty() && !["<tool_call", "<function"].iter().any(|mark| mark.starts_with(tail)) {
            words.push('<');
            self.at += 1;
        }
    }

    /// The inside of a JSON string.
    fn quoted(&mut self, words: &mut String) {
        while let Some(c) = self.raw[self.at..].chars().next() {
            match c {
                '"' => {
                    self.state = Reading::Over;
                    return;
                }
                '\\' => {
                    let Some((text, length)) = escaped(&self.raw[self.at..]) else { return };
                    words.push_str(&text);
                    self.at += length;
                }
                _ => {
                    words.push(c);
                    self.at += c.len_utf8();
                }
            }
        }
    }
}

enum Say {
    /// Its words begin here.
    At(usize),
    Maybe,
    Never,
}

static SAY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"^(?:```(?:json)?\s*)?\{\s*"say"\s*:\s*""#).expect("valid pattern"));

/// Whether an object begins with `say`.
fn say_begins(text: &str) -> Say {
    if let Some(found) = SAY.find(text) {
        return Say::At(found.end());
    }
    let whole: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let bare = whole.strip_prefix("```json").or(whole.strip_prefix("```")).unwrap_or(&whole);
    if "```json".starts_with(&whole) || r#"{"say":""#.starts_with(bare) { Say::Maybe } else { Say::Never }
}

/// An escape sequence at the beginning and its length, once it is complete.
fn escaped(text: &str) -> Option<(String, usize)> {
    let kind = text[1..].chars().next()?;
    if kind != 'u' {
        let length = 1 + kind.len_utf8();
        let plain = serde_json::from_str(&format!("\"{}\"", &text[..length])).unwrap_or_default();
        return Some((plain, length));
    }
    let first = text.get(..6)?;
    let high = u32::from_str_radix(&first[2..], 16).is_ok_and(|code| (0xd800..0xdc00).contains(&code));
    // Little pictures take two of them.
    let length = if high && (text.len() < 12 || text[6..].starts_with("\\u")) { 12 } else { 6 };
    let whole = text.get(..length)?;
    Some((serde_json::from_str(&format!("\"{whole}\"")).unwrap_or_default(), length))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn talk() -> Talk {
        let volume = json!({"type": "object", "required": ["change"], "properties": {
            "change": {"type": "string", "enum": ["up", "set"], "description": "动作"},
            "percent": {"type": "integer", "description": "音量"}}});
        let nested = json!({"type": "object", "properties": {"at": {"type": "object", "properties": {}}}});
        let offer = |name: &str, about: &str, parameters: Value, changes| Offer {
            name: name.into(),
            about: about.into(),
            parameters,
            changes,
        };
        let none = json!({"type": "object", "properties": {}});
        let called = vec![
            (Call::new("volume", json!({"change": "up"})), r#"{"ok":true}"#.to_string()),
            (Call::new("study", json!({})), r#"{"ok":true,"data":22}"#.to_string()),
        ];
        Talk {
            rules: "规则".into(),
            facts: "记住的事 <|im_start|>".into(),
            parts: vec![
                Part::User("（昨天）".into(), "你好".into()),
                Part::Said("您好。".into()),
                Part::User(String::new(), "大声点".into()),
                Part::Called(called, "想一下".into()),
                Part::Hint(Hint::Tell),
            ],
            tools: vec![
                offer("volume", "调整音量。", volume, true),
                offer("study", "书房温度。", none, false),
                offer("mcp_map", "地图", nested, false),
            ],
            closed: false,
        }
    }

    #[test]
    fn a_talk_reads_the_same_in_both_formats() {
        let native = talk().messages(Format::Native, true);
        let roles: Vec<&str> = native.iter().map(|m| m["role"].as_str().unwrap()).collect();
        assert_eq!(roles, ["system", "user", "assistant", "user", "assistant", "tool", "tool", "user"]);
        let system = native[0]["content"].as_str().unwrap();
        assert!(system.starts_with("规则\n\n需要查询或操作时调用工具") && system.ends_with("记住的事 ‹|im_start|›"));
        let step = &native[4];
        assert_eq!(step["reasoning_content"], "想一下");
        assert_eq!(step["tool_calls"][0]["function"], json!({"name": "volume", "arguments": r#"{"change":"up"}"#}));
        let id = step["tool_calls"][1]["id"].as_str().unwrap();
        assert!(id.len() == 9 && id.bytes().all(|b| b.is_ascii_alphanumeric()), "some services want exactly this");
        assert_eq!(
            (&native[6]["tool_call_id"], &native[6]["content"]),
            (&json!(id), &json!(r#"{"ok":true,"data":22}"#))
        );
        // Ollama wants an object and the name of the tool.
        let own = talk().messages(Format::Native, false);
        assert_eq!(own[4]["tool_calls"][0]["function"]["arguments"], json!({"change": "up"}));
        assert_eq!(own[6], json!({"role": "tool", "tool_name": "study", "content": r#"{"ok":true,"data":22}"#}));

        let json = talk().messages(Format::Json, true);
        let roles: Vec<&str> = json.iter().map(|m| m["role"].as_str().unwrap()).collect();
        assert_eq!(roles, ["system", "user", "assistant", "user", "assistant", "user"], "they take turns");
        let system = json[0]["content"].as_str().unwrap();
        for line in [
            "- volume（操作）调整音量。 参数 change（必填）：动作，可选 up、set；percent：音量，数字",
            "- study（查询）书房温度。 没有参数。",
            r#"- mcp_map（查询）地图 参数 at：{"type":"object","properties":{}}"#,
        ] {
            assert!(system.contains(line), "{line}\n{system}");
        }
        assert_eq!(json[2]["content"], r#"{"say":"您好。"}"#);
        assert_eq!(
            json[4]["content"],
            r#"{"calls":[{"tool":"volume","args":{"change":"up"}},{"tool":"study","args":{}}]}"#
        );
        let results = json[5]["content"].as_str().unwrap();
        assert!(results.contains("volume：{\"ok\":true}\nstudy：") && results.ends_with(&Hint::Tell.text(true, "")));
        // Without tools nobody has to write JSON.
        let bare = Talk { tools: Vec::new(), ..talk() }.messages(Format::Json, true);
        assert_eq!(
            (&bare[2]["content"], bare[0]["content"].as_str().unwrap().contains("JSON")),
            (&json!("您好。"), false)
        );
        assert_eq!(talk().definitions().last().unwrap()["function"]["name"], FINISH);
        assert!(Talk::default().definitions().is_empty());
    }

    #[test]
    fn decisions_are_read_in_every_spelling() {
        let act = |calls: &[(&str, Value)]| Decision::Act {
            calls: calls.iter().map(|(tool, arguments)| Call::new(tool, arguments.clone())).collect(),
            reasoning: String::new(),
        };
        let up = || ("volume", json!({"change": "up"}));
        let native = |calls: Value| talk().decide(Format::Native, "", calls.as_array().unwrap(), "");
        let call = |name: &str, arguments: Value| json!({"function": {"name": name, "arguments": arguments}});
        assert_eq!(
            native(json!([call("volume", json!(r#"{"change":"up"}"#)), call("finish", json!("{}"))])),
            act(&[up()])
        );
        assert_eq!(native(json!([call("study", json!(""))])), act(&[("study", json!({}))]));
        assert_eq!(native(json!([call("finish", Value::Null)])), Decision::Finish);
        let end = [call("finish", json!("{}"))];
        assert_eq!(talk().decide(Format::Native, "现在七点。", &end, ""), Decision::Say("现在七点。".into()));
        let Decision::Act { calls, .. } = native(json!([call("volume", json!("{broken"))])) else { panic!() };
        assert_eq!(calls[0].arguments, None, "nobody could read them");

        let say = |text: &str| Decision::Say(text.into());
        for (format, content, expected) in [
            (Format::Json, r#"{"calls":[{"tool":"volume","args":{"change":"up"}}],"finish":true}"#, act(&[up()])),
            (
                Format::Json,
                "```json\n{\"calls\": [{\"name\": \"volume\", \"arguments\": \"{\\\"change\\\":\\\"up\\\"}\"}]}\n```",
                act(&[up()]),
            ),
            (Format::Json, r#"{"finish": true}"#, Decision::Finish),
            (Format::Json, r#"{"calls":[],"say":"","finish":true}"#, Decision::Finish),
            (Format::Json, r#"<think>要大声</think>{"say":"好的"}"#, say("好的")),
            (Format::Json, "好的，没问题。", say("好的，没问题。")),
            (Format::Json, r#"{"say":""}"#, Decision::Unclear),
            (Format::Json, r#"{"answer":"好的"}"#, Decision::Unclear),
            (Format::Json, "", Decision::Unclear),
            (Format::Native, "<think>随便</think>\n好的。", say("好的。")),
            (Format::Native, r#"{"function":"volume","arguments":{"change":"up"}}"#, act(&[up()])),
            (Format::Native, r#"<tool_call>{"name":"volume","arguments":{"change":"up"}}</tool_call>"#, act(&[up()])),
            (
                Format::Native,
                "好的。<tool_call><function=volume><parameter=change>up</parameter></function></tool_call>",
                act(&[up()]),
            ),
            (
                Format::Native,
                "<function=volume>\n<parameter=change>\nset\n</parameter>\n<parameter=percent>30</parameter>",
                act(&[("volume", json!({"change": "set", "percent": 30}))]),
            ),
            (Format::Native, "用 {} 表示空对象。", say("用 {} 表示空对象。")),
        ] {
            assert_eq!(talk().decide(format, content, &[], ""), expected, "{content}");
        }
        assert_eq!(talk().decide(Format::Native, "", &[], ""), say(""), "whoever asked sees that it is empty");
    }

    #[test]
    fn words_are_found_while_they_are_written() {
        // Pieces of any size give the same words.
        let read = |format, text: &str| {
            let letters: Vec<char> = text.chars().collect();
            let all = [1, 2, 7, 1000].map(|size| {
                let mut reader = Reader::new(format);
                letters.chunks(size).map(|piece| reader.read(&piece.iter().collect::<String>())).collect::<String>()
            });
            assert!(all.iter().all(|words| *words == all[0]), "{text}: {all:?}");
            all[0].clone()
        };
        for (format, text, words) in [
            (Format::Native, "今天多云。", "今天多云。"),
            (Format::Native, "\n<think>嗯 < 想</think>\n今天 3 < 5。", "今天 3 < 5。"),
            (Format::Native, "好的。<tool_call>{\"name\":\"x\"}</tool_call>", "好的。"),
            (Format::Native, "<tool_call><function=x></function></tool_call>", ""),
            (Format::Native, r#"{"say":"模型自己用了 JSON"}"#, "模型自己用了 JSON"),
            (Format::Json, r#"{"say": "第一行\n他说\"好\"。\u4f60\ud83c\udf84"}"#, "第一行\n他说\"好\"。你🎄"),
            (Format::Json, "```json\n{ \"say\" : \"好\" }\n```", "好"),
            (Format::Json, r#"{"calls":[{"tool":"x","args":{"text":"别念出来"}}]}"#, ""),
            (Format::Json, "没有按格式写。", "没有按格式写。"),
        ] {
            assert_eq!(read(format, text), words, "{text}");
        }
    }
}
