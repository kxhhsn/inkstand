//! What an application says about itself: `app.json` in its folder.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::releases::newer;
use crate::render::Panel;
use crate::util::{Res, chars, input};

pub const FILE: &str = "app.json";
/// Where the program of an application begins. What it shows is in a file of
/// its own for every kind of screens, see [`file_of`].
pub const MAIN: &str = "main.js";

/// The file with everything that an application shows on one kind of screens.
pub fn file_of(panel: Panel) -> String {
    format!("{}.js", panel.id())
}

/// The names of all kinds of screens, for messages.
fn all_screens() -> String {
    Panel::ALL.map(Panel::id).join("、")
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Manifest {
    /// Small letters, digits and dashes. It names its folder and never changes.
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub author: String,
    /// The lowest version of this program that it works with.
    pub inkstand: String,
    /// The kinds of screens it was made for, each on its own.
    pub screens: BTreeMap<String, Stage>,
    /// Its timers go on while nobody sees it.
    pub background: bool,
    /// What it wants to know of the dashboard: `weather`, `quotes`, `music`.
    pub uses: Vec<String>,
    /// Hosts it may ask.
    pub network: Vec<String>,
    pub settings: Vec<Setting>,
    pub uploads: Option<Uploads>,
    /// A page of its own for the settings.
    pub page: Option<String>,
    pub tools: Vec<Ability>,
}

/// How an application appears on one kind of screens.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stage {
    /// It draws all of the panel, without the line with its name and the time.
    pub fullscreen: bool,
    /// It wants to know when somebody swipes. A touch is reported a moment
    /// later then.
    pub swipes: bool,
    /// It draws a card for the start page.
    pub card: bool,
    /// It shows a conversation with the assistant itself instead of leaving
    /// its place to it.
    pub talk: bool,
    /// What the keys of a NOTE4 do, for the line at the bottom: a key or two,
    /// such as `上下`, and what happens.
    pub keys: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Setting {
    pub key: String,
    pub label: String,
    pub help: String,
    /// `text`, `number`, `toggle`, `choice` or `secret`.
    #[serde(rename = "type")]
    pub kind: String,
    pub default: Value,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
    /// Value and name of each choice.
    pub options: Vec<(String, String)>,
}

/// Files that the user gives to the application.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Uploads {
    pub label: String,
    pub help: String,
    /// As in a web page, for example `.gif,image/png`.
    pub accept: String,
}

/// Something the assistant can do with it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ability {
    pub name: String,
    pub title: String,
    /// Tells the model what it is good for.
    pub description: String,
    /// What somebody may say, for the page.
    pub example: String,
    pub changes: bool,
    /// A JSON schema of an object.
    pub parameters: Value,
}

/// Whether a text can be the name of an application.
pub fn is_id(text: &str) -> bool {
    (1..=32).contains(&text.len())
        && text.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !text.starts_with('-')
        && !text.ends_with('-')
}

fn is_word(text: &str) -> bool {
    (1..=40).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

impl Manifest {
    /// Read and check it. What is said here is for whoever writes one.
    pub fn read(data: &[u8]) -> Res<Self> {
        let me: Self = match serde_json::from_slice(data) {
            Ok(me) => me,
            Err(e) => return input(format!("{FILE} 无法解析：{e}")),
        };
        me.check()?;
        Ok(me)
    }

    fn check(&self) -> Res<()> {
        let wrong = |what: &str| input(format!("{FILE}：{what}"));
        if !is_id(&self.id) {
            return wrong("id 只能包含小写字母、数字和连字符，最多 32 个字符。");
        }
        if super::BUILT_IN.iter().any(|app| app.id == self.id) {
            return wrong("这个 id 已由内置应用使用。");
        }
        if self.name.trim().is_empty() || chars(&self.name) > 16 {
            return wrong("name 须为 1 到 16 个字。");
        }
        let numbers = !self.version.is_empty()
            && self.version.len() <= 24
            && self.version.split('.').all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()));
        if !numbers {
            return wrong("version 须为数字，例如 1.0。");
        }
        if chars(&self.description) > 80 {
            return wrong("description 最多 80 个字。");
        }
        // Another version of this program may know more of them.
        if !Panel::ALL.into_iter().any(|panel| self.fits(panel)) {
            return wrong(&format!(
                "screens 须写明适配哪些屏幕，可以是 {}，例如 {{\"papers3\": {{}}}}。",
                all_screens()
            ));
        }
        if self.uses.iter().any(|name| !matches!(name.as_str(), "weather" | "quotes" | "music")) {
            return wrong("uses 只能包含 weather、quotes 与 music。");
        }
        let host = |h: &String| !h.is_empty() && h.len() <= 200 && !h.contains(['/', ' ', '@']);
        if self.network.len() > 20 || !self.network.iter().all(host) {
            return wrong("network 须为主机名，例如 api.example.com，不带 https://。");
        }
        let long = |(key, purpose): &(String, String)| key.is_empty() || chars(key) + chars(purpose) > 12;
        if self.screens.values().any(|stage| stage.keys.len() > 4 || stage.keys.iter().any(long)) {
            return wrong("keys 最多 4 组，每组写明按键与用途，例如 [\"上下\", \"选择\"]。");
        }
        if self.settings.len() > 40 || self.tools.len() > 12 {
            return wrong("最多 40 项 settings 和 12 项 tools。");
        }
        for setting in &self.settings {
            if !is_word(&setting.key) || setting.label.is_empty() {
                return wrong("settings 的每一项都要有 key（字母、数字、下划线）和 label。");
            }
            if !matches!(setting.kind.as_str(), "text" | "number" | "toggle" | "choice" | "secret") {
                return wrong("settings 的 type 须为 text、number、toggle、choice 或 secret。");
            }
            if setting.kind == "choice" && setting.options.is_empty() {
                return wrong("type 为 choice 时要写出 options，例如 [[\"4\", \"4 × 4\"]]。");
            }
        }
        for tool in &self.tools {
            if !is_word(&tool.name) || tool.description.is_empty() {
                return wrong("tools 的每一项都要有 name（字母、数字、下划线）和 description。");
            }
            if !tool.parameters.is_null() && tool.parameters["type"] != "object" {
                return wrong("tools 的 parameters 须为 type 是 object 的 JSON Schema。");
            }
        }
        if self.page.as_ref().is_some_and(|page| !super::package::is_name(page) || !page.ends_with(".html")) {
            return wrong("page 须为应用文件夹中的 .html 文件。");
        }
        Ok(())
    }

    /// Why this program cannot run it.
    pub fn trouble(&self) -> Option<String> {
        let own = env!("CARGO_PKG_VERSION");
        newer(&self.inkstand, own)
            .then(|| format!("“{}”需要砚屏 {} 或更高版本，请先更新软件。", self.name, self.inkstand))
    }

    /// How it appears on a kind of screens, if it was made for that.
    pub fn on(&self, panel: Panel) -> Option<&Stage> {
        self.screens.get(panel.id())
    }

    pub fn fits(&self, panel: Panel) -> bool {
        self.on(panel).is_some()
    }

    /// Whoever writes an application may have mistyped a name.
    pub fn check_names(&self) -> Res<()> {
        match self.screens.keys().find(|name| Panel::named(name).is_none()) {
            Some(name) => input(format!("{FILE}：没有名为 {name} 的屏幕，可以是 {}。", all_screens())),
            None => Ok(()),
        }
    }

    /// Settings as they are before anybody has changed them.
    pub fn usual(&self) -> Map<String, Value> {
        self.settings.iter().map(|s| (s.key.clone(), s.usual())).collect()
    }
}

impl Setting {
    fn usual(&self) -> Value {
        match self.kind.as_str() {
            "toggle" => json!(self.default == true),
            "number" => json!(self.default.as_f64().or(self.min).unwrap_or(0.0)),
            "choice" => {
                let first = || self.options.first().map_or("", |(value, _)| value);
                json!(self.default.as_str().unwrap_or_else(first))
            }
            _ => json!(self.default.as_str().unwrap_or("")),
        }
    }

    /// A submitted value, if it is one of those that are possible.
    pub fn accept(&self, value: &Value) -> Res<Value> {
        let good = match self.kind.as_str() {
            "toggle" => value.is_boolean(),
            "number" => value.as_f64().is_some_and(|n| {
                n.is_finite() && self.min.is_none_or(|min| n >= min) && self.max.is_none_or(|max| n <= max)
            }),
            "choice" => value.as_str().is_some_and(|v| self.options.iter().any(|(option, _)| option == v)),
            _ => value.as_str().is_some_and(|text| chars(text) <= 2000),
        };
        if good { Ok(value.clone()) } else { input(format!("“{}”的值无效。", self.label)) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(change: Value) -> Res<Manifest> {
        let mut all = json!({"id": "a-1", "name": "样例", "version": "1.0", "screens": {"papers3": {}}});
        all.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
        Manifest::read(all.to_string().as_bytes())
    }

    #[test]
    fn only_a_sound_manifest_is_accepted() {
        let m = read(json!({"later": 1})).unwrap();
        assert!(m.fits(Panel::Wide) && !m.fits(Panel::Note) && m.trouble().is_none());
        let both = read(json!({"screens": {"papers3": {"card": true}, "note4": {}}})).unwrap();
        assert!(both.on(Panel::Wide).unwrap().card && !both.on(Panel::Note).unwrap().card);
        // A screen of a later version is no reason to refuse it, but a mistake
        // of whoever writes it.
        let later = read(json!({"screens": {"note4": {}, "paper9": {}}})).unwrap();
        assert!(!later.fits(Panel::Wide) && later.check_names().is_err() && both.check_names().is_ok());
        assert!(read(json!({"inkstand": "99.0"})).unwrap().trouble().unwrap().contains("99.0"));
        for bad in [
            json!({"id": "../a"}),
            json!({"id": "weather"}),
            json!({"id": "A"}),
            json!({"name": " "}),
            json!({"version": "1.x"}),
            json!({"version": ""}),
            json!({"screens": {"paper9": {}}}),
            json!({"screens": {}}),
            json!({"screens": ["papers3"]}),
            json!({"network": ["https://a.example"]}),
            json!({"uses": ["memory"]}),
            json!({"screens": {"note4": {"keys": [["", "选择"]]}}}),
            json!({"screens": {"note4": {"keys": [["确认", "说明写得太长所以放不下"]]}}}),
            json!({"page": "../x.html"}),
            json!({"page": "main.js"}),
            json!({"settings": [{"key": "a b", "label": "x", "type": "text"}]}),
            json!({"settings": [{"key": "a", "label": "x", "type": "date"}]}),
            json!({"settings": [{"key": "a", "label": "x", "type": "choice"}]}),
            json!({"tools": [{"name": "x"}]}),
            json!({"tools": [{"name": "x", "description": "y", "parameters": {"type": "string"}}]}),
            json!({"settings": "none"}),
        ] {
            assert!(read(bad.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn settings_have_usual_values_and_limits() {
        let m = read(json!({"settings": [
            {"key": "size", "label": "棋盘", "type": "choice", "options": [["4", "4 × 4"], ["5", "5 × 5"]]},
            {"key": "speed", "label": "速度", "type": "number", "min": 1, "max": 9},
            {"key": "sound", "label": "声音", "type": "toggle", "default": true},
            {"key": "word", "label": "名字", "type": "text", "default": "小砚"}]}))
        .unwrap();
        assert_eq!(json!(m.usual()), json!({"size": "4", "speed": 1.0, "sound": true, "word": "小砚"}));
        let accepted = |i: usize, value: Value| m.settings[i].accept(&value).is_ok();
        assert!(accepted(0, json!("5")) && !accepted(0, json!("6")) && !accepted(0, json!(5)));
        assert!(accepted(1, json!(9)) && !accepted(1, json!(10)) && !accepted(1, json!("3")));
        assert!(accepted(2, json!(false)) && !accepted(2, json!("on")));
        assert!(accepted(3, json!("")) && !accepted(3, json!("长".repeat(2001))));
    }
}
