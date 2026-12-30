//! Private memory: what was said, and what the user wants to be remembered.
//!
//! Known secrets are removed before anything is stored. A damaged file is
//! reported and never overwritten.

use std::collections::VecDeque;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::LazyLock;

use parking_lot::Mutex;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::util::{self, Fail, Res, chars, clip, unix_now};

/// Kept for looking things up. A model only sees the latest ones.
pub const MAX_TURNS: usize = 3000;
/// When there are more, so many go at once.
const OLDEST: usize = 100;
const MAX_FACTS: usize = 30;
const MAX_TEXT: usize = 4000;
const MAX_FILE: u64 = 12 * 1024 * 1024;
const REDACTED: &str = "[已隐藏]";

static SECRET_FIELD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)((?:weatherapi[_-]?key|api[_-]?key|authorization|access[_-]?token)["']?\s*[:=]\s*["']?)([^\s,"';&}]+)"#,
    )
    .expect("valid pattern")
});
static BEARER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)(\bbearer\s+)([^\s,"';&}]+)"#).expect("valid pattern"));

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Turn {
    pub transcript: String,
    pub reply: String,
    /// When it was said, or 0 if that is not known.
    #[serde(default, skip_serializing_if = "is_unknown")]
    pub at: i64,
    /// The program did something for it or looked it up, or there was no
    /// answer. A model that reads such a reply as its own words learns to say
    /// the same without doing anything.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub done: bool,
}

fn is_unknown(at: &i64) -> bool {
    *at == 0
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Context {
    pub facts: Vec<String>,
    pub turns: Vec<Turn>,
}

pub struct Memory {
    path: PathBuf,
    data: Mutex<Option<Context>>,
    secrets: Mutex<Vec<String>>,
}

fn unreadable(message: &str) -> Fail {
    Fail::Io(message.into())
}

impl Memory {
    pub fn new(path: PathBuf) -> Self {
        Self { path, data: Mutex::new(None), secrets: Mutex::default() }
    }

    /// Texts to remove wherever they appear, longest first.
    pub fn set_secrets(&self, mut secrets: Vec<String>) {
        secrets.retain(|s| !s.is_empty());
        secrets.sort_by_key(|s| std::cmp::Reverse(s.len()));
        secrets.dedup();
        *self.secrets.lock() = secrets;
    }

    fn sanitize(&self, text: &str) -> String {
        let mut text = text.to_string();
        for secret in self.secrets.lock().iter() {
            if text.contains(secret.as_str()) {
                text = text.replace(secret.as_str(), REDACTED);
            }
        }
        let text = SECRET_FIELD.replace_all(&text, format!("${{1}}{REDACTED}"));
        let text = BEARER.replace_all(&text, format!("${{1}}{REDACTED}"));
        clip(&text, MAX_TEXT).to_string()
    }

    fn read(&self) -> Res<Context> {
        let file = match fs::File::open(&self.path) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Context::default()),
            Err(_) => return Err(unreadable("无法读取本地记忆。")),
        };
        if file.metadata().is_ok_and(|m| m.len() > MAX_FILE) {
            return Err(unreadable("本地记忆文件过大，已停止读取和写入。"));
        }
        #[derive(Deserialize)]
        struct Stored {
            version: u32,
            turns: Vec<Turn>,
            #[serde(default)]
            facts: Vec<String>,
        }
        let stored: Stored = serde_json::from_reader(io::BufReader::new(file))
            .map_err(|_| unreadable("本地记忆文件无法解析，已停止读取和写入。"))?;
        if stored.version != 1 {
            return Err(unreadable("本地记忆文件格式无效，已停止读取和写入。"));
        }
        let last = |n: usize, len: usize| len.saturating_sub(n);
        let turns = &stored.turns[last(MAX_TURNS, stored.turns.len())..];
        let facts = &stored.facts[last(MAX_FACTS, stored.facts.len())..];
        // The limits and the secrets may have changed since it was written.
        let clean =
            |t: &Turn| Turn { transcript: self.sanitize(&t.transcript), reply: self.sanitize(&t.reply), ..t.clone() };
        Ok(Context {
            turns: turns.iter().map(clean).collect(),
            facts: facts.iter().filter(|f| !f.trim().is_empty()).map(|f| self.sanitize(f)).collect(),
        })
    }

    pub fn all(&self) -> Res<Context> {
        let mut slot = self.data.lock();
        if slot.is_none() {
            *slot = Some(self.read()?);
        }
        Ok(slot.as_ref().expect("just loaded").clone())
    }

    /// Change it, unless `edit` finds that nothing is different.
    fn change(&self, edit: impl FnOnce(&mut Context) -> Res<bool>) -> Res<()> {
        let mut slot = self.data.lock();
        let mut data = match slot.as_ref() {
            Some(data) => data.clone(),
            None => self.read()?,
        };
        if edit(&mut data)? {
            if data.turns.len() > MAX_TURNS {
                data.turns.drain(..data.turns.len() - MAX_TURNS + OLDEST);
            }
            data.facts.drain(..data.facts.len().saturating_sub(MAX_FACTS));
            let out = json!({"version": 1, "turns": data.turns, "facts": data.facts});
            let raw = serde_json::to_vec(&out).map_err(|_| unreadable("无法保存本地记忆。"))?;
            util::write_private(&self.path, &raw).map_err(|_| unreadable("无法保存本地记忆。"))?;
        }
        *slot = Some(data);
        Ok(())
    }

    /// Keep a question and its answer. `done` as in [`Turn`].
    pub fn append(&self, transcript: &str, reply: &str, done: bool) -> Res<()> {
        let at = unix_now() as i64;
        let turn = Turn { transcript: self.sanitize(transcript), reply: self.sanitize(reply), at, done };
        self.change(|d| {
            d.turns.push(turn);
            Ok(true)
        })
    }

    /// Remember something, instead of the fact with the number `replaces` if
    /// there is one.
    pub fn keep_fact(&self, fact: &str, replaces: &str) -> Res<()> {
        let fact = self.sanitize(fact.trim());
        if fact.is_empty() {
            return Err(Fail::Input("记忆内容不能为空。".into()));
        }
        self.change(|d| {
            if !replaces.is_empty() && !d.facts.iter().any(|f| fact_id(f) == replaces) {
                return Err(Fail::Input("没有这个编号。".into()));
            }
            d.facts.retain(|f| *f != fact && fact_id(f) != replaces);
            d.facts.push(fact.clone());
            Ok(true)
        })
    }

    pub fn edit_fact(&self, original: &str, replacement: &str) -> Res<()> {
        let replacement = self.sanitize(replacement.trim());
        if replacement.is_empty() {
            return Err(Fail::Input("修改后的记忆不能为空。".into()));
        }
        self.change(|d| {
            if !d.facts.iter().any(|f| f == original) {
                return Err(Fail::Input("此条记忆已改变，请刷新。".into()));
            }
            d.facts.retain(|f| f != original && *f != replacement);
            d.facts.push(replacement.clone());
            Ok(true)
        })
    }

    pub fn delete_fact(&self, fact: &str) -> Res<()> {
        self.change(|d| {
            let before = d.facts.len();
            d.facts.retain(|f| f != fact);
            Ok(d.facts.len() != before)
        })
    }

    /// Forget a single exchange.
    pub fn delete_turn(&self, transcript: &str, at: i64) -> Res<()> {
        self.change(|d| {
            let before = d.turns.len();
            d.turns.retain(|t| t.at != at || t.transcript != transcript);
            Ok(d.turns.len() != before)
        })
    }

    /// Erase the conversation; what the user wanted to be remembered stays.
    pub fn clear_turns(&self) -> Res<()> {
        self.change(|d| {
            d.turns.clear();
            Ok(true)
        })
    }

    pub fn clear_facts(&self) -> Res<()> {
        self.change(|d| {
            d.facts.clear();
            Ok(true)
        })
    }
}

/// The number by which a model names a fact. It stays the same until somebody
/// changes the fact.
pub fn fact_id(fact: &str) -> String {
    format!("m{}", &util::sha256_hex(fact.as_bytes())[..6])
}

/// What a model gets to know of before: the latest facts, which take at most
/// half of the characters, and the latest talk from before a moment.
///
/// Most of the time the talk begins with the same turn as for the question
/// before, because a server has to read everything anew that comes after a
/// change. So if it gets too much, half of it goes at once.
pub fn for_model(all: &Context, before: i64, limit: usize, budget: usize) -> Context {
    let mut room = budget / 2;
    let fits = |fact: &&String| {
        let left = room.checked_sub(chars(fact));
        room = left.unwrap_or(0);
        left.is_some()
    };
    let mut facts: Vec<String> = all.facts.iter().rev().take_while(fits).cloned().collect();
    facts.reverse();
    let room = budget - facts.iter().map(|fact| chars(fact)).sum::<usize>();
    let size = |turn: &Turn| chars(&turn.transcript) + chars(&turn.reply);
    let (mut turns, mut used) = (VecDeque::new(), 0);
    for turn in all.turns.iter().filter(|turn| !turn.done && turn.at < before) {
        turns.push_back(turn);
        used += size(turn);
        if turns.len() <= limit && used <= room {
            continue;
        }
        while turns.len() > 1 && (turns.len() > limit.div_ceil(2) || used > room / 2) {
            used -= turns.pop_front().map_or(0, size);
        }
        if limit == 0 || used > room {
            (turns, used) = (VecDeque::new(), 0);
        }
    }
    Context { facts, turns: turns.into_iter().cloned().collect() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory() -> (tempfile::TempDir, Memory) {
        let dir = tempfile::tempdir().unwrap();
        let memory = Memory::new(dir.path().join("memory.json"));
        (dir, memory)
    }

    #[test]
    fn turns_and_facts_survive_a_restart() {
        let (dir, m) = memory();
        m.append("你好", "你好呀", false).unwrap();
        m.keep_fact("我住在上海", "").unwrap();
        m.keep_fact("我住在北京", &fact_id("我住在上海")).unwrap();
        assert!(m.keep_fact("我住在杭州", "m000000").is_err() && m.keep_fact(" ", "").is_err());
        m.keep_fact("我喜欢茶", "").unwrap();
        m.keep_fact("我喜欢茶", "").unwrap();
        let again = Memory::new(dir.path().join("memory.json"));
        let all = again.all().unwrap();
        assert_eq!(all.facts, ["我住在北京", "我喜欢茶"]);
        assert_eq!(all.turns.len(), 1);
        again.edit_fact("我喜欢茶", "我喜欢咖啡").unwrap();
        assert!(again.edit_fact("我喜欢茶", "x").is_err());
        again.delete_fact("我住在北京").unwrap();
        again.clear_turns().unwrap();
        assert_eq!(again.all().unwrap(), Context { facts: vec!["我喜欢咖啡".into()], turns: vec![] });
    }

    #[test]
    fn secrets_never_reach_the_file() {
        let (dir, m) = memory();
        m.set_secrets(vec!["sk-secret-value".into(), String::new()]);
        m.append("我的密钥是 sk-secret-value", "api_key=abc123 Bearer xyz.987", false).unwrap();
        let raw = fs::read_to_string(dir.path().join("memory.json")).unwrap();
        for secret in ["sk-secret-value", "abc123", "xyz.987"] {
            assert!(!raw.contains(secret), "{raw}");
        }
        assert!(raw.contains(REDACTED));
    }

    #[test]
    fn a_damaged_file_is_left_alone() {
        let (dir, m) = memory();
        let path = dir.path().join("memory.json");
        fs::write(&path, "{broken").unwrap();
        assert!(m.append("a", "b", false).is_err() && m.all().is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "{broken");
    }

    #[test]
    fn a_model_sees_the_latest_talk() {
        let turn = |at: i64, transcript: &str, done: bool| Turn {
            transcript: transcript.into(),
            reply: "回答".into(),
            at,
            done,
        };
        let turns = vec![
            turn(1, "讲个故事", false),
            turn(2, "下一首", true),
            turn(3, "再短一点", false),
            turn(9, "刚说的", false),
        ];
        let all = Context { facts: vec!["我喜欢喝茶".into(), "车在三楼".into()], turns };
        let seen = |limit, budget| {
            let seen = for_model(&all, 9, limit, budget);
            (seen.facts.len(), seen.turns.iter().map(|t| t.transcript.clone()).collect::<Vec<_>>().join(" "))
        };
        assert_eq!(seen(20, 1000), (2, "讲个故事 再短一点".into()), "no reports, and nothing that is known already");
        assert_eq!(seen(1, 1000), (2, "再短一点".into()));
        assert_eq!(seen(20, 14), (1, "再短一点".into()), "the latest come first");
        assert_eq!(seen(0, 0), (0, String::new()));
    }

    #[test]
    fn the_beginning_of_the_talk_changes_seldom() {
        let turn = |i: usize| Turn { transcript: format!("第 {i} 句"), reply: "好".repeat(40), at: 1, done: false };
        // At most 20 turns, and at most 500 characters.
        for (limit, budget, least, most) in [(20, 12_000, 10, 20), (20, 500, 5, 11)] {
            let mut all = Context::default();
            let (mut first, mut changes) = (String::new(), 0);
            for i in 0..200 {
                all.turns.push(turn(i));
                let seen = for_model(&all, 9, limit, budget).turns;
                assert!(seen.last() == all.turns.last() && seen.len() <= most, "{i}: {}", seen.len());
                assert!(seen.len() >= least.min(i + 1), "{i}: {}", seen.len());
                if seen[0].transcript != first {
                    (first, changes) = (seen[0].transcript.clone(), changes + 1);
                }
            }
            assert!(changes <= 200 / least + 1, "{changes}");
        }
    }

    #[test]
    fn old_entries_are_dropped() {
        let (_dir, m) = memory();
        let turns: Vec<_> = (0..MAX_TURNS + 5).map(|i| json!({"transcript": i.to_string(), "reply": "x"})).collect();
        let path = _dir.path().join("memory.json");
        fs::write(&path, json!({"version": 1, "turns": turns}).to_string()).unwrap();
        m.append("新的", "x", false).unwrap();
        let all = Memory::new(path).all().unwrap();
        let kept = MAX_TURNS - OLDEST;
        assert_eq!((all.turns.len(), all.turns[0].transcript.as_str(), all.turns[0].at), (kept, "106", 0));
        let last = all.turns.last().unwrap();
        assert!(last.transcript == "新的" && last.at > 1_700_000_000);
        m.delete_turn("新的", last.at).unwrap();
        m.delete_turn("107", 1).unwrap();
        assert_eq!(m.all().unwrap().turns.len(), kept - 1);
    }
}
