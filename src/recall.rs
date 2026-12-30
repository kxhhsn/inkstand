//! Finding something in the memory again: by its words, by how they sound,
//! and by the days on which it was said.
//!
//! No word has to match exactly. Every conversation gets points for the parts
//! it shares with the words, where rare parts count more than common ones.

use std::collections::HashSet;

use jiff::ZonedDateTime as Zoned;
use jiff::civil::{Date, Weekday};
use jiff::tz::TimeZone;

use crate::memory::{Context, Turn};
use crate::sound;

/// Share of the question that has to be found.
const ENOUGH: f64 = 0.34;

/// From one moment to another, in seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub from: i64,
    pub to: i64,
}

impl Span {
    /// From the beginning of one day to that of another.
    pub fn between(first: Date, end: Date, zone: &TimeZone) -> Self {
        let at = |day: Date, never: i64| {
            day.to_zoned_datetime(zone.clone()).map_or(never, |time| time.timestamp().as_second())
        };
        Self { from: at(first, i64::MIN), to: at(end, i64::MAX) }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub facts: Vec<String>,
    /// The best ones first.
    pub turns: Vec<Turn>,
}

// ------------------------------------------------------------------ words

fn is_han(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{9fff}')
}

/// Pairs of characters, single characters and whole Latin words with their
/// importance.
fn parts(words: &str) -> Vec<(String, f64)> {
    let mut out: Vec<(String, f64)> = Vec::new();
    let mut add = |part: String, weight: f64| {
        if !out.iter().any(|(known, _)| *known == part) {
            out.push((part, weight));
        }
    };
    let words = words.to_lowercase().replace(['-', '_'], "");
    let mut rest = words.as_str();
    while let Some(first) = rest.chars().next() {
        let same = |c: char| {
            if is_han(first) { is_han(c) } else { first.is_alphanumeric() && c.is_alphanumeric() && !is_han(c) }
        };
        let end = rest.find(|c: char| !same(c)).unwrap_or(rest.len()).max(first.len_utf8());
        let run: Vec<char> = rest[..end].chars().collect();
        if is_han(first) {
            for pair in run.windows(2) {
                add(pair.iter().collect(), 1.0);
            }
            for c in &run {
                add(c.to_string(), if run.len() == 1 { 1.0 } else { 0.3 });
            }
        } else if first.is_alphanumeric() {
            add(run.into_iter().collect(), 1.5);
        }
        rest = &rest[end..];
    }
    out
}

/// A text with everything that is needed to compare it.
struct Text {
    words: String,
    sounds: Vec<String>,
}

impl Text {
    fn new(text: &str) -> Self {
        // Wi-Fi and wifi are the same.
        let words = text.to_lowercase().replace(['-', '_'], "");
        Self { words, sounds: sound::syllables(text) }
    }

    /// 1 for the same characters, less if it only sounds the same.
    fn has(&self, part: &str, spoken: &[String]) -> f64 {
        if self.words.contains(part) {
            1.0
        } else if spoken.len() > 1 && self.sounds.windows(spoken.len()).any(|w| w == spoken) {
            0.7
        } else {
            0.0
        }
    }
}

struct Part {
    text: String,
    spoken: Vec<String>,
    weight: f64,
    /// It appears in at least one of the texts.
    known: bool,
}

struct Question(Vec<Part>);

impl Question {
    /// Weigh the parts by how rare they are in these texts.
    fn new(words: &str, texts: &[&Text]) -> Self {
        let all = texts.len() as f64;
        let weigh = |(text, weight): (String, f64)| {
            let spoken = sound::syllables(&text);
            let count = texts.iter().filter(|t| t.has(&text, &spoken) > 0.0).count();
            // Words nobody ever used cannot tell the texts apart.
            let rare = if count == 0 { 0.5 } else { (1.0 + all / (1.0 + count as f64)).ln() / (1.0 + all).ln() };
            Part { text, spoken, weight: weight * rare, known: count > 0 }
        };
        Self(parts(words).into_iter().map(weigh).collect())
    }

    /// How well a text fits, from 0 to 1: it should have what the others have
    /// of the question, and that should be a good part of the question.
    fn share(&self, text: &Text) -> f64 {
        let sum = |parts: &mut dyn Iterator<Item = f64>| parts.sum::<f64>();
        let found = sum(&mut self.0.iter().map(|p| text.has(&p.text, &p.spoken) * p.weight));
        if found == 0.0 {
            return 0.0;
        }
        let known = sum(&mut self.0.iter().filter(|p| p.known).map(|p| p.weight));
        let all = sum(&mut self.0.iter().map(|p| p.weight));
        found / known * (found / all).sqrt()
    }
}

/// Look for a question within a time. If only the time is wrong, what was
/// found elsewhere is returned with `true`; if only the words are, everything
/// from that time.
pub fn look(memory: &Context, question: &str, span: Option<Span>, limit: usize) -> (Found, bool) {
    let found = search(memory, question, span, limit);
    if span.is_none() || !found.turns.is_empty() {
        return (found, false);
    }
    let elsewhere = search(memory, question, None, limit);
    if !elsewhere.turns.is_empty() {
        return (elsewhere, true);
    }
    (Found { facts: found.facts, ..search(memory, "", span, limit) }, false)
}

/// Look for words, or for everything within a time if there are none.
fn search(memory: &Context, words: &str, span: Option<Span>, limit: usize) -> Found {
    let inside = |t: &Turn| span.is_none_or(|s| (s.from..s.to).contains(&t.at));
    if parts(words).is_empty() {
        let latest = memory.turns.iter().rev().filter(|t| span.is_some() && inside(t));
        return Found { facts: Vec::new(), turns: latest.take(limit).cloned().collect() };
    }
    let facts: Vec<Text> = memory.facts.iter().map(|f| Text::new(f)).collect();
    let said: Vec<(Text, Text)> =
        memory.turns.iter().map(|t| (Text::new(&t.transcript), Text::new(&t.reply))).collect();
    // How rare a word is follows from everything, not only from that time.
    let texts: Vec<&Text> = facts.iter().chain(said.iter().flat_map(|(a, b)| [a, b])).collect();
    let question = Question::new(words, &texts);

    let mut good: Vec<(f64, &String)> = memory.facts.iter().zip(&facts).map(|(f, t)| (question.share(t), f)).collect();
    good.retain(|(share, _)| *share >= ENOUGH);
    good.sort_by(|a, b| b.0.total_cmp(&a.0));
    let newest = memory.turns.last().map_or(0, |t| t.at);
    let mut best: Vec<(f64, &Turn)> = Vec::new();
    for (turn, (user, reply)) in memory.turns.iter().zip(&said).filter(|(t, _)| inside(t)) {
        let share = question.share(user).max(question.share(reply) * 0.8);
        if share < ENOUGH {
            continue;
        }
        let days = (newest - turn.at).max(0) as f64 / 86_400.0;
        best.push((share + 0.08 * (-days / 30.0).exp(), turn));
    }
    best.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.at.cmp(&a.1.at)));
    // The same question asked several times has one answer.
    let mut seen = HashSet::new();
    let turns = best.into_iter().map(|(_, turn)| turn).filter(|t| seen.insert((&t.transcript, &t.reply)));
    Found {
        facts: good.into_iter().take(limit).map(|(_, f)| f.clone()).collect(),
        turns: turns.take(limit).cloned().collect(),
    }
}

// ------------------------------------------------------------------- time

/// `昨天 18:20`, or with the date if it is longer ago.
pub fn moment(at: i64, now: &Zoned) -> String {
    let Ok(time) = jiff::Timestamp::from_second(at) else { return String::new() };
    if at <= 0 {
        return String::new();
    }
    let time = time.to_zoned_datetime(now.time_zone().clone());
    let days = time.date().until(now.date()).map_or(99, |s| s.get_days());
    let week = ["一", "二", "三", "四", "五", "六", "日"][time.weekday().since(Weekday::Monday) as usize % 7];
    let clock = time.strftime("%H:%M");
    match days {
        0 => format!("今天 {clock}"),
        1 => format!("昨天 {clock}"),
        2 => format!("前天 {clock}"),
        _ if time.year() == now.year() => format!("{} 月 {} 日 周{week} {clock}", time.month(), time.day()),
        _ => format!("{} 年 {} 月 {} 日 {clock}", time.year(), time.month(), time.day()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> Zoned {
        "2026-12-24T20:00:00+08:00[Asia/Shanghai]".parse().unwrap()
    }

    fn at(text: &str) -> i64 {
        format!("{text}:00+08:00[Asia/Shanghai]").parse::<Zoned>().unwrap().timestamp().as_second()
    }

    fn memory() -> Context {
        let turn = |time: &str, user: &str, reply: &str| Turn {
            transcript: user.into(),
            reply: reply.into(),
            at: at(time),
            done: false,
        };
        Context {
            facts: vec!["我喜欢喝龙井茶".into(), "家里的 Wi-Fi 叫 Sunrise".into(), "女儿的生日是三月五号".into()],
            turns: vec![
                turn("2026-12-10T09:00", "推荐一道简单的晚餐", "番茄鸡蛋面，简单又暖胃。"),
                turn("2026-12-16T18:30", "我把车停在了地下二层 C 区", "好的，祝你购物愉快。"),
                turn("2026-12-18T10:00", "明天上海会下雨吗", "会下雨。上海明天小雨。"),
                turn("2026-12-20T21:00", "快递放在物业那里了", "记得带上取件码去拿。"),
                turn("2026-12-23T08:10", "我上次说车停在哪里", "抱歉，我没有找到相关的记录。"),
                turn("2026-12-23T19:00", "放一首晴天", "正在播放周杰伦的《晴天》。"),
            ],
        }
    }

    fn found(words: &str) -> Vec<String> {
        search(&memory(), words, None, 5).turns.into_iter().map(|t| t.transcript).collect()
    }

    #[test]
    fn other_words_find_the_same_thing() {
        for words in ["停车位置", "车停哪了", "停车", "车 停在"] {
            assert!(found(words).contains(&"我把车停在了地下二层 C 区".to_string()), "{words}: {:?}", found(words));
        }
        assert_eq!(found("快递")[0], "快递放在物业那里了");
        assert_eq!(found("取件码")[0], "快递放在物业那里了", "answers count as well");
        assert_eq!(found("快弟")[0], "快递放在物业那里了", "a recogniser writes what it hears");
        assert!(found("护照").is_empty() && found("").is_empty());
        let facts = |words: &str| search(&memory(), words, None, 5).facts;
        assert_eq!(facts("喝茶"), ["我喜欢喝龙井茶"]);
        assert_eq!(facts("女儿生日"), ["女儿的生日是三月五号"]);
        assert_eq!(facts("wifi 名字"), ["家里的 Wi-Fi 叫 Sunrise"]);
    }

    #[test]
    fn a_time_is_enough() {
        let day = |text: &str| text.parse::<Date>().unwrap();
        let span = |first: &str, end: &str| Some(Span::between(day(first), day(end), now().time_zone()));
        let found = |words: &str, span| {
            let (found, elsewhere) = look(&memory(), words, span, 5);
            (found.turns.into_iter().map(|t| t.transcript).collect::<Vec<_>>(), elsewhere)
        };
        let yesterday = span("2026-12-23", "2026-12-24");
        assert_eq!(found("", yesterday).0, ["放一首晴天", "我上次说车停在哪里"]);
        assert_eq!(found("停车", span("2026-12-14", "2026-12-21")).0, ["我把车停在了地下二层 C 区"]);
        assert!(found("", span("2026-12-22", "2026-12-23")).0.is_empty());
        assert_eq!(found("快递", yesterday), (vec!["快递放在物业那里了".into()], true), "it was another day");
        assert_eq!(Span::between(Date::MIN, Date::MAX, &TimeZone::UTC).to, i64::MAX);
    }

    #[test]
    fn a_long_memory_is_searched_quickly() {
        let mut long = memory();
        let talk = ["明天天气怎么样", "放一首周杰伦的歌", "现在几点了", "茅台股价多少", "给我讲个关于海边的故事"];
        for i in 0..crate::memory::MAX_TURNS as i64 {
            let text = talk[i as usize % talk.len()];
            let reply = format!("这是第 {i} 次的回答，内容比问题要长一些，大概有四十个字左右，这样才像真的对话。");
            long.turns.push(Turn { transcript: text.into(), reply, at: at("2026-12-23T20:00") + i, done: false });
        }
        let started = std::time::Instant::now();
        assert!(search(&long, "停车", None, 5).turns[0].transcript.contains("停在"));
        assert_eq!(search(&long, "快递", None, 5).turns[0].transcript, "快递放在物业那里了");
        assert!(started.elapsed().as_millis() < 1500, "{:?}", started.elapsed());
    }

    #[test]
    fn moments_for_people() {
        assert_eq!(moment(at("2026-12-24T18:20"), &now()), "今天 18:20");
        assert_eq!(moment(at("2026-12-23T08:05"), &now()), "昨天 08:05");
        assert_eq!(moment(at("2026-12-16T18:30"), &now()), "12 月 16 日 周三 18:30");
        assert_eq!(moment(at("2025-12-16T18:30"), &now()), "2025 年 12 月 16 日 18:30");
        assert_eq!(moment(0, &now()), "");
    }
}
