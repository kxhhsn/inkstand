//! Everything the assistant can do: the abilities of this program, the user's
//! own addresses, and the tools of other services (MCP). All of them are
//! described and used in the same way.
//!
//! A model decides which to use. What is checked here is only whether that is
//! allowed and possible, never what somebody may have meant.
//!
//! A new ability is a row in [`OWN`] and an arm in [`Core::use_own`].

use std::sync::LazyLock;
use std::time::Duration;

use serde_json::{Map, Value, json};

use super::Core;
use crate::ai::talk::Offer;
use crate::config::{Config, Permission};
use crate::dates;
use crate::mcp::Bound;
use crate::queries::{self, Query};
use crate::sources::Kind;
use crate::util::{Fail, Trouble, clip};

/// Longest result a model gets to read.
const RESULT: usize = 6000;
const PATIENCE: Duration = Duration::from_secs(15);
/// Music services show their songs on slow pages.
const MUSIC: Duration = Duration::from_secs(30);
/// Somewhat more than the services take themselves.
const ADDRESS: Duration = Duration::from_secs(12);
const SERVICE: Duration = Duration::from_secs(35);

/// An ability of this program.
pub struct Own {
    pub name: &'static str,
    /// Where it stands on the page.
    pub group: &'static str,
    pub title: &'static str,
    /// What somebody may say, for the page.
    pub example: &'static str,
    about: &'static str,
    changes: bool,
    parameters: Value,
}

pub static OWN: LazyLock<Vec<Own>> = LazyLock::new(|| {
    let own = |group, name, title, example, changes, about, properties: Value, required: &[&str]| {
        let parameters = json!({"type": "object", "properties": properties, "required": required,
            "additionalProperties": false});
        Own { name, group, title, example, about, changes, parameters }
    };
    let text = |about: &str| json!({"type": "string", "maxLength": 200, "description": about});
    let one = |about: &str, options: &[&str]| json!({"type": "string", "enum": options, "description": about});
    let whole = |about: &str, low: i64, high: i64| json!({"type": "integer", "minimum": low, "maximum": high, "description": about});
    let texts = |about: &str, most: u64| json!({"type": "array", "items": {"type": "string", "maxLength": 100}, "minItems": 1, "maxItems": most, "description": about});
    let places = ["local", "server", "radio", "netease", "qq", "kugou"];
    let kinds = Kind::ALL.map(Kind::id);
    let days: Vec<&str> = dates::festivals().collect();
    vec![
        own(
            "music",
            "music_play",
            "点歌",
            "“放一首晴天”“来点适合下雨天听的歌”",
            true,
            "播放音乐。知道歌名或歌手就填 song、artist，电台名也填在 song；按心情、场景、风格点歌就填 mood，程序会给出候选歌曲，由你挑出编号后用 ids 再调用一次；随便放一首就填 any。",
            json!({
                "song": text("歌名或电台名"),
                "artist": text("歌手"),
                "any": {"type": "boolean", "description": "随便放一首时填 true"},
                "mood": text("心情、场景或风格，例如 安静、适合开车、古典"),
                "language": one("只限定语言时填", &["中文", "英文", "日文", "韩文", "外语"]),
                "source": one("来源，用户指定了才填：local 本地，server 音乐服务器，radio 电台，netease 网易云，qq，kugou 酷狗", &places),
                "ids": texts("歌曲编号，可以填多首，最合适的在前", 50),
            }),
            &[],
        ),
        own(
            "music",
            "music_control",
            "播放控制",
            "“下一首”“快进三十秒”",
            true,
            "控制音乐：next 换一首，previous 上一首，pause 暂停，resume 继续，stop 停止，restart 从头播放，seek 快进或后退。没有在播放时，next、previous、resume 会开始播放。",
            json!({
                "action": one("动作", &["next", "previous", "pause", "resume", "stop", "restart", "seek"]),
                "count": whole("next、previous 跳过几首，默认 1", 1, 50),
                "seconds": whole("seek 的秒数，后退为负数", -3600, 3600),
            }),
            &["action"],
        ),
        own(
            "music",
            "music_search",
            "查找歌曲",
            "“收藏了哪些电台”“热歌榜有什么”",
            false,
            "列出一个来源里的歌曲或电台和它们的编号，不会播放。用户问有什么歌、有哪些电台时使用；不填 words 就列出曲库、热歌榜或收藏的电台。",
            json!({"words": text("歌名或歌手中的字"), "source": one("来源，默认 local", &places)}),
            &[],
        ),
        own(
            "music",
            "music_place",
            "播放设备",
            "“换到 NOTE4 播放”",
            true,
            "选择由电脑还是 NOTE4 播放音乐。",
            json!({"place": one("设备", &["computer", "note4"])}),
            &["place"],
        ),
        own(
            "weather",
            "weather",
            "天气查询",
            "“明天上海会下雨吗”",
            false,
            "查询一个城市现在的天气和今后十天的预报。",
            json!({"city": text("不填就是用户所在的城市")}),
            &[],
        ),
        own(
            "quotes",
            "quote",
            "最新报价",
            "“茅台股价多少”“黄金和比特币哪个涨得多”",
            false,
            "查询股票、基金、指数、汇率、金属、能源、加密货币的最新价格和今日涨跌，可以一次查几个。查自选时填屏幕上的全部名称。",
            json!({"names": texts("规范名称或代码，例如 贵州茅台、标普500", 12)}),
            &["names"],
        ),
        own(
            "quotes",
            "quote_history",
            "近一日走势",
            "“黄金今天走势怎么样”",
            false,
            "查询一个品种最近一天的价格走势。",
            json!({"name": text("规范名称或代码")}),
            &["name"],
        ),
        own(
            "memory",
            "memory_save",
            "记住",
            "“记住我的车停在三楼”",
            true,
            "记住用户要求记住的事。新内容取代旧内容时，用 replaces 填旧内容的编号。",
            json!({"text": {"type": "string", "minLength": 1, "maxLength": 500, "description": "要记住的内容"},
                "replaces": text("被取代的编号")}),
            &["text"],
        ),
        own(
            "memory",
            "memory_find",
            "查找记忆",
            "“上周我说车停在哪里”",
            false,
            "查找用户让你记住的事和以前的对话，结果带编号和时间。",
            json!({"words": text("要找的内容，只看某段时间的对话就不填"), "from": text("从哪天起，格式 2026-12-20"),
                "to": text("到哪天为止，包括这一天")}),
            &[],
        ),
        own(
            "memory",
            "memory_delete",
            "删除记忆",
            "“忘掉我的生日”",
            true,
            "删除一条记住的事。",
            json!({"id": text("这条内容的编号")}),
            &["id"],
        ),
        own(
            "device",
            "show_page",
            "打开页面",
            "“打开比特币行情”“切换到网易云”“打开 2048”",
            true,
            "让屏幕显示一个页面。",
            json!({
                "page": one("home 首页，weather 天气，forecast 未来几天，quotes 行情，music 正在播放和歌词，songs 歌单和切换音源，clock 时钟或锁屏，calendar 日历，apps 全部应用，app 用户安装的某个应用",
                    &["home", "weather", "forecast", "quotes", "music", "songs", "clock", "calendar", "apps", "app"]),
                "item": text("要显示某个城市、某个行情、某个音源的歌单或某个应用时填它的名称"),
            }),
            &["page"],
        ),
        own(
            "device",
            "screen_key",
            "屏幕按键",
            "“往右翻一页”“返回”",
            true,
            "和按遥控器一样操作屏幕：在当前页面上移动、确认或返回。",
            json!({"key": one("按键", &["up", "down", "left", "right", "confirm", "back"])}),
            &["key"],
        ),
        own(
            "device",
            "volume",
            "音量",
            "“声音小一点”“音量调到 30”",
            true,
            "调整音量。",
            json!({"change": one("动作", &["up", "down", "mute", "unmute", "set"]),
                "percent": whole("change 为 set 时的音量", 0, 100)}),
            &["change"],
        ),
        own(
            "device",
            "data_sources",
            "查看数据来源",
            "“天气用的是哪家的数据”",
            false,
            "查看天气或行情现在使用的数据来源，以及可以换成哪些。",
            json!({"kind": one("数据", &kinds)}),
            &["kind"],
        ),
        own(
            "device",
            "data_source",
            "更换数据来源",
            "“天气换个信息源”",
            true,
            "更换天气或行情的数据来源：weather 天气，shares 股票、基金和指数，rates 外汇和贵金属，coins 加密货币。",
            json!({"kind": one("数据", &kinds), "name": text("来源名称；只说换一个就填 next")}),
            &["kind", "name"],
        ),
        own(
            "device",
            "date",
            "日期",
            "“离过年还有几天”",
            false,
            "计算某个日期或节日是星期几、离今天有几天、农历是哪天。什么都不填就是今天。",
            json!({"date": text("公历日期，格式 2027-01-31"), "festival": one("节日", &days),
                "lunar": text("农历的月和日，格式 08-15")}),
            &[],
        ),
    ]
});

/// A tool, wherever it comes from.
#[derive(Clone)]
pub struct Tool {
    /// The name models see.
    pub name: String,
    /// What the user calls it.
    pub title: String,
    pub about: String,
    pub parameters: Value,
    pub changes: bool,
    pub permission: Permission,
    /// It is given up after this time.
    pub patience: Duration,
    pub(super) origin: Origin,
}

#[derive(Clone)]
pub(super) enum Origin {
    Own(&'static str),
    /// An application and the name of its tool there.
    App(&'static str, String),
    Address(Box<Query>),
    Service(Bound),
}

impl Tool {
    /// One of the user's own addresses.
    pub fn address(query: Query) -> Self {
        Self {
            name: query.alias(),
            title: query.name.clone(),
            about: query.purpose(),
            parameters: query.schema(),
            changes: query.changes,
            permission: query.permission,
            patience: ADDRESS,
            origin: Origin::Address(Box::new(query)),
        }
    }

    pub fn offer(&self) -> Offer {
        let (name, about) = (self.name.clone(), self.about.clone());
        Offer { name, about, parameters: self.parameters.clone(), changes: self.changes }
    }

    /// Its name, if it belongs to this program.
    pub fn own_name(&self) -> Option<&'static str> {
        if let Origin::Own(name) = self.origin { Some(name) } else { None }
    }

    /// Where it stands on the page.
    pub fn group(&self) -> &'static str {
        match self.origin {
            Origin::Own(name) => OWN.iter().find(|own| own.name == name).map_or("", |own| own.group),
            Origin::App(..) => "apps",
            Origin::Address(_) => "http",
            Origin::Service(_) => "mcp",
        }
    }

    /// Whether a second try may help when it does not answer.
    pub fn is_remote(&self) -> bool {
        !matches!(self.origin, Origin::Own(_) | Origin::App(..))
    }

    /// What it changes, if after that nobody has to know of an earlier change
    /// of the same.
    pub fn subject(&self) -> Option<&'static str> {
        match self.origin {
            Origin::Own("music_play" | "music_control") => Some("music"),
            Origin::Own("show_page" | "screen_key") => Some("page"),
            Origin::Own("volume") => Some("volume"),
            Origin::Own("music_place") => Some("place"),
            _ => None,
        }
    }
}

/// What a tool has done or found out.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// Something is different now. The sentence tells what, and is meant for
    /// the user.
    Done(String),
    /// The same, and what could have been taken instead.
    Picked(String, Value),
    /// Something is different now, and this is what a service said to that.
    Changed(Value),
    Found(Value),
    /// Nothing has happened yet, because the model has to choose.
    Choose(Value),
}

/// Structured answers arrive as text.
pub(super) fn data(text: String) -> Value {
    serde_json::from_str(&text).unwrap_or(Value::String(text))
}

pub type Result = std::result::Result<Outcome, Trouble>;

/// What a service of somebody else has answered.
fn heard(tool: &Tool, text: String) -> Outcome {
    if tool.changes { Outcome::Changed(data(text)) } else { Outcome::Found(data(text)) }
}

/// What a model gets to read about a call.
pub fn told(result: &Result, changes: bool) -> String {
    let mut answer = Map::new();
    match result {
        Ok(Outcome::Done(report)) => {
            answer.insert("ok".into(), json!(true));
            answer.insert("report".into(), json!(report));
        }
        Ok(Outcome::Picked(report, others)) => {
            answer.insert("ok".into(), json!(true));
            answer.insert("report".into(), json!(report));
            answer.extend(others.as_object().cloned().unwrap_or_default());
        }
        // The own tools give an object, which needs no name.
        Ok(Outcome::Found(Value::Object(data))) if !data.contains_key("ok") => {
            answer.insert("ok".into(), json!(true));
            answer.extend(data.clone());
        }
        Ok(Outcome::Found(data) | Outcome::Changed(data)) => {
            answer.insert("ok".into(), json!(true));
            answer.insert("data".into(), data.clone());
        }
        Ok(Outcome::Choose(data)) => {
            answer.insert("ok".into(), json!(false));
            answer.insert("executed".into(), json!("no"));
            answer.extend(data.as_object().cloned().unwrap_or_default());
        }
        Err(trouble) => {
            answer.insert("ok".into(), json!(false));
            answer.insert("error".into(), json!(trouble.reason.text()));
            if changes {
                answer.insert("executed".into(), json!(if trouble.maybe_done { "unknown" } else { "no" }));
            }
        }
    }
    let text = Value::Object(answer).to_string();
    let short = clip(&text, RESULT);
    if short.len() < text.len() { format!("{short}…（太长，后面的省略了）") } else { text }
}

impl Core {
    /// Every tool there is now, also those that are switched off.
    pub fn tools(&self, config: &Config) -> Vec<Tool> {
        let usable = |tool: &&Own| match tool.name {
            "music_place" => config.has_note(),
            _ => tool.group != "memory" || config.memory_enabled,
        };
        let own = OWN.iter().filter(usable).map(|tool| Tool {
            name: tool.name.into(),
            title: tool.title.into(),
            about: tool.about.into(),
            parameters: tool.parameters.clone(),
            changes: tool.changes,
            permission: config.permission(tool.name),
            patience: if tool.group == "music" { MUSIC } else { PATIENCE },
            origin: Origin::Own(tool.name),
        });
        let addresses = self.queries.list().into_iter().map(Tool::address);
        let services = self.mcp.available().into_iter().map(|bound| Tool {
            name: bound.alias.clone(),
            title: bound.tool.clone(),
            about: bound.about.clone(),
            parameters: bound.schema.clone(),
            changes: bound.changes,
            permission: bound.permission,
            patience: SERVICE,
            origin: Origin::Service(bound),
        });
        own.chain(self.app_tools(config)).chain(addresses).chain(services).collect()
    }

    /// The abilities of this program for the page.
    pub fn catalog(&self) -> Value {
        let row = |t: &Own| {
            json!({"name": t.name, "group": t.group, "title": t.title, "example": t.example,
            "changes": t.changes, "usual": Permission::usual(t.name)})
        };
        let tools: Vec<Value> = OWN.iter().map(row).chain(self.app_abilities()).collect();
        json!({"tools": tools, "prompt": crate::prompts::DEFAULT})
    }

    /// Use a tool with arguments that were checked before.
    pub(super) async fn use_tool(&self, tool: &Tool, arguments: &Map<String, Value>) -> Result {
        match &tool.origin {
            Origin::Own(name) => self.use_own(name, arguments).await,
            Origin::App(id, name) => super::apps::answer(tool.changes, self.apps.use_tool(id, name, arguments).await),
            Origin::Address(query) => Ok(match query.ask(&self.http, "", arguments).await? {
                // Only with words of the user it is a sentence.
                queries::Answer::Sentence(text) if tool.changes && !query.template.is_empty() => Outcome::Done(text),
                queries::Answer::Sentence(text) | queries::Answer::Data(text) => heard(tool, text),
            }),
            Origin::Service(bound) => Ok(heard(tool, self.mcp.invoke(bound, arguments).await?)),
        }
    }

    async fn use_own(&self, name: &str, arguments: &Map<String, Value>) -> Result {
        let text = |key: &str| arguments.get(key).and_then(Value::as_str).unwrap_or("").trim();
        let number = |key: &str| arguments.get(key).and_then(Value::as_i64);
        let list = |key: &str| -> Vec<&str> {
            arguments.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect()
        };
        match name {
            "music_play" => {
                let wish = super::choose::Wish {
                    song: text("song"),
                    artist: text("artist"),
                    mood: text("mood"),
                    language: text("language"),
                    source: text("source"),
                    ids: list("ids"),
                    any: arguments.get("any") == Some(&Value::Bool(true)),
                };
                self.play_wish(wish).await
            }
            "music_control" => {
                let (count, seconds) = (number("count").unwrap_or(1), number("seconds").unwrap_or(10));
                self.steer(text("action"), count as isize, seconds as f64).await
            }
            "music_search" => self.list_songs(text("words"), text("source")).await,
            "music_place" => Ok(Outcome::Done(self.move_music(text("place") == "note4")?)),
            "weather" => self.tell_weather(text("city")).await,
            "quote" => self.tell_prices(&list("names")).await,
            "quote_history" => self.tell_history(text("name")).await,
            "memory_save" => self.save_fact(text("text"), text("replaces")).await,
            "memory_find" => self.find_memory(text("words"), text("from"), text("to")),
            "memory_delete" => self.forget_fact(text("id")).await,
            "show_page" => Ok(Outcome::Done(self.show_page(text("page"), text("item")).await?)),
            "screen_key" => self.press_key(text("key")).await,
            "volume" => self.set_loudness(text("change"), number("percent")).await,
            "data_sources" => Ok(Outcome::Found(self.known_sources(text("kind"))?)),
            "data_source" => Ok(Outcome::Done(self.change_source(text("kind"), text("name"))?)),
            "date" => super::abilities::tell_date(text("date"), text("festival"), text("lunar")),
            _ => Err(Fail::Input("没有这个工具".into()).into()),
        }
    }
}

/// What is wrong with arguments, so that a model can correct them.
pub fn complaint(schema: &Value, arguments: &Map<String, Value>) -> Option<String> {
    if crate::mcp::schema::valid(schema, &Value::Object(arguments.clone())) != Some(false) {
        return None;
    }
    let none = Map::new();
    let known = schema["properties"].as_object().unwrap_or(&none);
    let required = schema["required"].as_array().into_iter().flatten().filter_map(Value::as_str);
    let missing: Vec<&str> = required.filter(|name| !arguments.contains_key(*name)).collect();
    if !missing.is_empty() {
        return Some(format!("缺少参数：{}", missing.join("、")));
    }
    let strange: Vec<&str> = arguments.keys().filter(|name| !known.contains_key(*name)).map(String::as_str).collect();
    if !strange.is_empty() && schema["additionalProperties"] == false {
        return Some(format!("没有这些参数：{}", strange.join("、")));
    }
    let fits = |name: &str, value: &Value| crate::mcp::schema::valid(&known[name], value) != Some(false);
    let wrong = arguments.iter().filter(|(name, value)| known.contains_key(*name) && !fits(name, value));
    let about = |(name, _): (&String, &Value)| {
        let rule = &known[name];
        let wants = rule["enum"]
            .as_array()
            .map(|all| format!("只能是 {}", all.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("、")));
        format!(
            "{name} {}",
            wants.unwrap_or_else(|| format!("的类型或范围不对，应为 {}", rule["type"].as_str().unwrap_or("别的值")))
        )
    };
    let wrong: Vec<String> = wrong.map(about).collect();
    Some(if wrong.is_empty() {
        "参数不完整或格式不对".into()
    } else {
        format!("参数不对：{}", wrong.join("；"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_reads_what_really_happened() {
        let fail = |maybe_done| Err(Trouble { reason: Fail::Input("超时".into()), maybe_done });
        for (result, changes, text) in [
            (Ok(Outcome::Done("音量 30%。".into())), true, r#"{"ok":true,"report":"音量 30%。"}"#),
            (
                Ok(Outcome::Picked("放了。".into(), json!({"others": []}))),
                true,
                r#"{"ok":true,"report":"放了。","others":[]}"#,
            ),
            (Ok(Outcome::Changed(json!({"a": 1}))), true, r#"{"ok":true,"data":{"a":1}}"#),
            (Ok(Outcome::Found(json!({"a": 1}))), false, r#"{"ok":true,"a":1}"#),
            (Ok(Outcome::Found(json!("晴"))), false, r#"{"ok":true,"data":"晴"}"#),
            (fail(false), false, r#"{"ok":false,"error":"超时"}"#),
            (fail(false), true, r#"{"ok":false,"error":"超时","executed":"no"}"#),
            (fail(true), true, r#"{"ok":false,"error":"超时","executed":"unknown"}"#),
        ] {
            assert_eq!(told(&result, changes), text);
        }
        assert!(told(&Ok(Outcome::Found(json!("x".repeat(9000)))), false).ends_with("（太长，后面的省略了）"));
    }

    #[test]
    fn complaints_say_what_to_change() {
        let schema = |name: &str| &OWN.iter().find(|tool| tool.name == name).unwrap().parameters;
        let about = |name: &str, arguments: Value| complaint(schema(name), arguments.as_object().unwrap());
        assert_eq!(about("volume", json!({"change": "set", "percent": 30})), None);
        assert_eq!(about("volume", json!({})).unwrap(), "缺少参数：change");
        assert_eq!(about("volume", json!({"change": "up", "by": 3})).unwrap(), "没有这些参数：by");
        assert_eq!(
            about("volume", json!({"change": "louder"})).unwrap(),
            "参数不对：change 只能是 up、down、mute、unmute、set"
        );
        assert_eq!(
            about("volume", json!({"change": "set", "percent": "30"})).unwrap(),
            "参数不对：percent 的类型或范围不对，应为 integer"
        );
        assert!(about("volume", json!({"change": "set", "percent": 300})).is_some());
        assert!(about("quote", json!({"names": "黄金"})).unwrap().contains("array"));
    }

    #[test]
    fn every_ability_has_a_place_and_a_name_of_its_own() {
        let groups = ["music", "weather", "quotes", "memory", "device"];
        let mut names: Vec<&str> = OWN.iter().map(|tool| tool.name).collect();
        assert!(
            OWN.iter().all(|tool| groups.contains(&tool.group) && !tool.title.is_empty() && !tool.example.is_empty())
        );
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), OWN.len());
    }
}
