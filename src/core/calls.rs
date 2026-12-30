//! What the assistant has done with its tools lately, so that the user can see
//! it on the page. It is kept in the memory of the program only, and what the
//! user has said is not in it.

use std::collections::VecDeque;
use std::time::Duration;

use parking_lot::Mutex;
use serde_json::{Map, Value, json};

use super::Core;
use super::abilities::page_title;
use super::shelves::Shelf;
use super::tools::{Outcome, Result, Tool};
use crate::memory::fact_id;
use crate::sources::Kind;
use crate::util::{chars, clip, unix_now};

/// Calls that are kept, and characters of what each has given back.
const KEPT: usize = 100;
const DETAILS: usize = 2000;
/// Characters of something the program does not understand.
const SHORT: usize = 80;

#[derive(Default)]
struct Log {
    /// Changes with every call, so that the page knows when to look.
    count: u64,
    calls: VecDeque<Value>,
}

#[derive(Default)]
pub struct Calls(Mutex<Log>);

impl Calls {
    fn add(&self, mut call: Value) {
        let mut log = self.0.lock();
        log.count += 1;
        call["id"] = json!(log.count);
        log.calls.push_front(call);
        log.calls.truncate(KEPT);
    }

    pub fn count(&self) -> u64 {
        self.0.lock().count
    }

    /// The latest first.
    pub fn list(&self) -> Value {
        json!(self.0.lock().calls)
    }

    /// Forget all of them, or those of a category.
    pub fn clear(&self, group: Option<&str>) {
        let mut log = self.0.lock();
        log.count += 1;
        log.calls.retain(|call| group.is_some_and(|group| call["group"] != group));
    }
}

/// A call whose end is not known yet.
pub(super) struct Begun {
    tool: Tool,
    arguments: Map<String, Value>,
    about: String,
}

fn short(text: &str) -> String {
    let cut = clip(text, SHORT);
    if cut.len() < text.len() { format!("{cut}…") } else { cut.into() }
}

fn plain(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        // Whole numbers may have been counted in halves.
        Value::Number(n) => match n.as_f64() {
            Some(whole) if whole.fract() == 0.0 && whole.abs() < 1e12 => format!("{:.0}", whole + 0.0),
            _ => n.to_string(),
        },
        Value::Array(list) => list.iter().map(plain).collect::<Vec<_>>().join("、"),
        other => other.to_string(),
    }
}

/// Those that are not empty.
fn words<'a>(parts: impl IntoIterator<Item = &'a str>) -> String {
    parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ")
}

/// A price in a few words, from what a model reads.
fn price(quote: &Value) -> String {
    let text = |name: &str| quote.get(name).map(plain).unwrap_or_default();
    let change = text("change_today");
    let now = words([text("name").as_str(), &text("price"), &text("unit").replace(' ', "/")]);
    if change.is_empty() { now } else { format!("{now}，{change}") }
}

/// What a tool of this program has found, in a few words.
fn found(tool: &str, data: &Value) -> String {
    let text = |name: &str| data.get(name).map(plain).unwrap_or_default();
    let count = |name: &str| data[name].as_array().map_or(0, Vec::len);
    match tool {
        "weather" => {
            let now = &data["now"];
            let today = data["days"].get(0).map(plain).unwrap_or_default();
            format!("现在{}，{}°；{today}", plain(&now["text"]), plain(&now["temperature"]))
        }
        "quote" => {
            let prices: Vec<String> = data["quotes"].as_array().into_iter().flatten().map(price).collect();
            let missing =
                if count("not_found") == 0 { "".into() } else { format!("；没有查到{}", text("not_found")) };
            format!("{}{missing}", prices.join("；"))
        }
        "quote_history" => price(&data["now"]),
        "memory_find" => format!("找到 {} 条记忆，{} 轮对话", count("facts"), count("conversations")),
        "music_search" => format!("{}，共 {} 首", text("source"), text("count")),
        "data_sources" => format!("{}：{}", text("data"), text("used_now")),
        "date" => {
            let days = match data["days_from_today"].as_i64().unwrap_or(0) {
                0 => "今天".to_string(),
                later if later > 0 => format!("还有 {later} 天"),
                ago => format!("{} 天前", -ago),
            };
            let day = words([text("festival").as_str(), &text("date"), &text("weekday")]);
            format!("{day}，{days}")
        }
        _ => short(&plain(data)),
    }
}

impl Core {
    /// What a call is about, in a few words. A fact that is about to be deleted
    /// has to be looked up before.
    pub(super) fn begin_call(&self, tool: &Tool, arguments: Option<&Map<String, Value>>) -> Begun {
        let arguments = arguments.cloned().unwrap_or_default();
        let text = |name: &str| arguments.get(name).map(plain).unwrap_or_default();
        let number = |name: &str| arguments.get(name).and_then(Value::as_i64);
        let source = Shelf::of(&text("source")).map(Shelf::name).unwrap_or_default();
        let about = match tool.own_name() {
            Some("music_play") => {
                let song = words([text("artist").as_str(), &text("song")]);
                let what = match () {
                    _ if arguments.contains_key("ids") => "选出的歌曲".into(),
                    _ if !song.is_empty() => song,
                    _ => words([text("mood").as_str(), &text("language")]),
                };
                words([if what.is_empty() { "随便一首" } else { &what }, source])
            }
            Some("music_control") => {
                let count = number("count").filter(|count| *count > 1);
                let seconds = number("seconds").unwrap_or(10);
                match (text("action").as_str(), count) {
                    ("next", None) => "下一首".into(),
                    ("next", Some(count)) => format!("往后 {count} 首"),
                    ("previous", None) => "上一首".into(),
                    ("previous", Some(count)) => format!("往前 {count} 首"),
                    ("pause", _) => "暂停".into(),
                    ("resume", _) => "继续播放".into(),
                    ("stop", _) => "停止".into(),
                    ("restart", _) => "从头播放".into(),
                    _ => format!("{} {} 秒", if seconds < 0 { "后退" } else { "快进" }, seconds.abs()),
                }
            }
            Some("music_search") => {
                words([text("words").as_str(), if source.is_empty() { "本地音乐" } else { source }])
            }
            Some("music_place") => if text("place") == "note4" { "NOTE4" } else { "电脑" }.into(),
            Some("weather") => match text("city") {
                city if city.is_empty() => self.config().cities[0].clone(),
                city => city,
            },
            Some("memory_delete") => {
                let facts = self.memory.all().map(|all| all.facts).unwrap_or_default();
                facts.into_iter().find(|fact| fact_id(fact) == text("id")).unwrap_or_default()
            }
            Some("memory_save") => text("text"),
            Some("show_page") => words([page_title(&text("page")), &text("item")]),
            Some("screen_key") => match text("key").as_str() {
                "up" => "上",
                "down" => "下",
                "left" => "左",
                "right" => "右",
                "confirm" => "确认",
                _ => "返回",
            }
            .into(),
            Some("volume") => match (text("change").as_str(), number("percent")) {
                ("set", Some(percent)) => format!("调到 {percent}%"),
                ("up", _) => "调大".into(),
                ("down", _) => "调小".into(),
                ("mute", _) => "静音".into(),
                ("unmute", _) => "取消静音".into(),
                _ => String::new(),
            },
            Some("data_sources" | "data_source") => {
                let name = text("name");
                let kind = Kind::parse(&text("kind")).map(Kind::name).unwrap_or_default();
                words([kind, if name == "next" { "换一个" } else { &name }])
            }
            // The rest has only arguments that are words already.
            _ => arguments.values().map(plain).collect::<Vec<_>>().join(" "),
        };
        Begun { tool: tool.clone(), arguments, about: short(&about) }
    }

    /// Let the user see what came of a call. `told` is what the model reads,
    /// and `asked` tells that the user has to agree first.
    pub(super) fn show_call(&self, call: Begun, result: &Result, told: &str, asked: bool, took: Duration) {
        let Begun { tool, arguments, about } = call;
        let end = match result {
            Ok(_) => "done",
            Err(_) if asked => "asked",
            Err(trouble) if trouble.maybe_done && tool.changes => "unsure",
            Err(_) => "failed",
        };
        let came = match result {
            Ok(Outcome::Done(report) | Outcome::Picked(report, _)) => report.clone(),
            Ok(Outcome::Choose(_)) => "找到一些歌曲，由模型挑选".into(),
            Ok(Outcome::Found(data) | Outcome::Changed(data)) => found(tool.own_name().unwrap_or_default(), data),
            Err(_) if asked => "还没有执行，要先得到您的同意".into(),
            Err(trouble) => trouble.reason.text().into(),
        };
        let result = if chars(told) > DETAILS { format!("{}…", clip(told, DETAILS)) } else { told.into() };
        self.calls.add(json!({"at": unix_now() as i64, "group": tool.group(), "title": tool.title, "about": about,
            "came": came, "end": end, "ms": took.as_millis() as u64, "arguments": arguments, "result": result}));
        self.touch();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_are_told_in_a_few_words() {
        let gold = json!({"name": "黄金", "price": 781.15, "unit": "元 克", "change_today": "上涨 0.38%"});
        for (tool, data, words) in [
            (
                "weather",
                json!({"now": {"text": "晴", "temperature": -1.0}, "days": ["12月28日 星期一 今天 晴 -3到2度"]}),
                "现在晴，-1°；12月28日 星期一 今天 晴 -3到2度",
            ),
            (
                "quote",
                json!({"quotes": [gold], "not_found": ["不存在"]}),
                "黄金 781.15 元/克，上涨 0.38%；没有查到不存在",
            ),
            ("quote_history", json!({"now": gold}), "黄金 781.15 元/克，上涨 0.38%"),
            ("memory_find", json!({"facts": [1], "conversations": []}), "找到 1 条记忆，0 轮对话"),
            ("music_search", json!({"source": "QQ 音乐", "count": 30, "songs": []}), "QQ 音乐，共 30 首"),
            ("data_sources", json!({"data": "天气", "used_now": "Open-Meteo"}), "天气：Open-Meteo"),
            (
                "date",
                json!({"date": "2027-02-06", "weekday": "星期六", "festival": "春节", "days_from_today": 40}),
                "春节 2027-02-06 星期六，还有 40 天",
            ),
            ("", json!("派送中"), "派送中"),
        ] {
            assert_eq!(found(tool, &data), words);
        }
        assert_eq!(chars(&found("", &json!("长".repeat(200)))), SHORT + 1);
    }

    #[test]
    fn only_the_latest_calls_are_kept() {
        let calls = Calls::default();
        for i in 0..KEPT + 5 {
            calls.add(json!({"group": if i % 2 == 0 { "memory" } else { "music" }}));
        }
        let ids = |calls: &Calls| {
            calls.list().as_array().unwrap().iter().map(|c| c["id"].as_u64().unwrap()).collect::<Vec<_>>()
        };
        assert_eq!((ids(&calls).len(), ids(&calls)[0], calls.count()), (KEPT, 105, 105));
        calls.clear(Some("memory"));
        assert!(ids(&calls).iter().all(|id| id % 2 == 0) && calls.count() == 106);
        calls.clear(None);
        assert!(ids(&calls).is_empty() && calls.count() == 107);
    }
}
