//! A spoken conversation, from the first sound to the end of the answer.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use log::{info, warn};
use parking_lot::Mutex;
use serde_json::json;
use tokio::sync::{mpsc, watch};
use tokio::task::AbortHandle;

use super::agent::{Request, say};
use super::pages::SHARED;
use super::{Core, Overlay, State};
use crate::ai::speech::Speaking;
use crate::ai::stream::join;
use crate::ai::talk::{Call, Part, Talk};
use crate::ai::{Loudness, raise, wav};
use crate::config::{Config, Role};
use crate::memory::{self, fact_id};
use crate::prompts::Hint;
use crate::queries::Query;
use crate::recall;
use crate::remote::atvv::Event;
use crate::util::{Fail, Res, chars, clip, input, service, unix_now};

const LISTENING: &str = "正在听…";
const TROUBLE: &str = "暂时无法处理";
/// A conversation is over when nobody has said anything for so long.
const PAUSE: Duration = Duration::from_secs(600);
/// Exchanges of a conversation, and characters in them, that a model gets to
/// read word for word. With more of them only the `LATEST` stay.
const RECENT: usize = 12;
const LATEST: usize = 4;
const ROOM: usize = 12_000;
/// A question whether something may be done can be answered for this long.
const AGREEING: Duration = Duration::from_secs(180);
/// What a tool has answered is cut to this length when there is no room.
const OLD_RESULT: usize = 300;
/// For a question that nobody waited to have answered.
const CUT_SHORT: &str = "（还没有回答就被打断）";
/// Characters of an answer that fit on the panel.
const PAGE: usize = 100;

/// What the user said, typed on the control page, or chose with a key.
enum Question {
    Sound(Arc<Vec<u8>>),
    Text(String),
    /// One of the user's own addresses.
    Endpoint(Box<Query>),
    /// Say the last answer once more.
    Again,
    /// An application has something to say: its name, and what.
    News(String, String),
}

#[derive(Default)]
pub struct Voice {
    /// Counts recordings; results of an earlier one are ignored.
    generation: u64,
    listening: bool,
    answering: bool,
    /// Settings at the start of the recording. A change while speaking must
    /// not send the sound to a service the user had not chosen then.
    config: Option<Arc<Config>>,
    caption: Option<AbortHandle>,
    answer: Option<AbortHandle>,
    /// The remote or screen that records, or did so for the last question.
    remote: String,
    /// The view that shows the conversation.
    view: String,
    /// The question that is being answered.
    open: Option<Open>,
    /// The present conversation, also with questions that were cut short.
    recent: VecDeque<Exchange>,
    /// The last question that got an answer, and that answer.
    answered: (String, String),
    /// When somebody pressed the voice key, or asked in another way.
    begun: Option<Instant>,
    ahead: Option<Ahead>,
    /// Calls the user has to agree to, and when that was found.
    asked: Vec<(Call, Instant)>,
}

/// A question and its answer.
#[derive(Clone)]
struct Exchange {
    said: String,
    /// All of it as the model has read and written it. The next question goes
    /// on from there, so nothing in it is changed without need.
    parts: Vec<Part>,
    /// What the user got to hear.
    answer: String,
    /// The answer is only a remark that there is none.
    unanswered: bool,
    begun: Instant,
    over: Instant,
    /// The time at which it was over, as the memory writes it down.
    time: i64,
}

impl Exchange {
    fn new(begun: Instant, moment: String, said: String) -> Self {
        let parts = vec![Part::User(moment, said.clone())];
        Self { said, parts, answer: String::new(), unanswered: false, begun, over: begun, time: 0 }
    }

    /// Whether the answer is more than the words of a model.
    fn is_report(&self) -> bool {
        self.unanswered || self.parts.iter().any(|part| matches!(part, Part::Called(..)))
    }

    /// The question is answered, or somebody did not wait for that.
    fn end(&mut self, cut_short: bool) {
        if cut_short && self.answer.is_empty() {
            (self.answer, self.unanswered) = (CUT_SHORT.into(), true);
        } else if cut_short {
            self.answer = format!("{}…", self.answer.trim_end_matches(['，', '、', '；', ',', ';', ' ']));
        }
        // The model may have written more than anybody has heard.
        if cut_short && matches!(self.parts.last(), Some(Part::Said(_))) {
            self.parts.pop();
        }
        match self.parts.last() {
            Some(Part::Said(_) | Part::Finished) => {}
            _ if self.unanswered => self.parts.push(Part::Hint(Hint::Unanswered)),
            _ => self.parts.push(Part::Said(self.answer.clone())),
        }
        (self.over, self.time) = (Instant::now(), unix_now() as i64);
    }

    fn size(&self) -> usize {
        let part = |part: &Part| match part {
            Part::User(moment, said) => chars(moment) + chars(said),
            Part::Said(text) => chars(text),
            Part::Called(calls, thoughts) => {
                chars(thoughts) + calls.iter().map(|(call, result)| call.size() + chars(result)).sum::<usize>()
            }
            Part::Hint(_) | Part::Finished => 100,
        };
        self.parts.iter().map(part).sum()
    }

    /// Keep only the beginning of long results.
    fn shorten(&mut self) {
        for part in &mut self.parts {
            let Part::Called(calls, thoughts) = part else { continue };
            thoughts.clear();
            for (_, result) in calls {
                let cut = clip(result, OLD_RESULT);
                if cut.len() < result.len() {
                    *result = format!("{cut}…");
                }
            }
        }
    }
}

/// What a server reads while the user is still speaking.
struct Ahead {
    talk: Talk,
    task: AbortHandle,
    /// Closed as soon as it has read everything.
    reading: watch::Receiver<()>,
}

struct Open {
    exchange: Exchange,
    /// The user wanted to see a page, so a song does not open its own.
    shown: bool,
    /// Whether it will be remembered, for the memory of this time.
    memory: Option<u64>,
}

impl Voice {
    /// The remote or the screen the last question was asked with; empty if it
    /// was typed.
    pub(super) fn remote(&self) -> &str {
        &self.remote
    }

    pub(super) fn view(&self) -> &str {
        &self.view
    }

    /// The question is answered, or somebody did not wait for that.
    fn close(&mut self, config: &Config, cut_short: bool) -> Option<Open> {
        let mut open = self.open.take()?;
        open.exchange.end(cut_short);
        if !open.exchange.unanswered {
            self.answered = (open.exchange.said.clone(), open.exchange.answer.clone());
        }
        if self.is_over(open.exchange.begun) {
            self.recent.clear();
        }
        self.recent.push_back(open.exchange.clone());
        // A model on this computer has no more room than this beside its tools.
        let few = config.local_context as usize * 3 / 8;
        self.make_room(if config.online_chat() { ROOM } else { ROOM.min(few) });
        Some(open)
    }

    /// Leave out the beginning of a long conversation. A model then has to read
    /// all of it anew, so this happens seldom and makes much room at once.
    fn make_room(&mut self, room: usize) {
        if self.recent.len() > RECENT {
            self.recent.drain(..self.recent.len() - LATEST);
        }
        let size = |recent: &VecDeque<Exchange>| recent.iter().map(Exchange::size).sum::<usize>();
        if size(&self.recent) <= room {
            return;
        }
        self.recent.iter_mut().rev().skip(1).for_each(Exchange::shorten);
        while self.recent.len() > 1 && size(&self.recent) > room / 2 {
            self.recent.pop_front();
        }
    }

    /// Whether what is said at this time begins a new conversation, because
    /// there was a long pause.
    fn is_over(&self, now: Instant) -> bool {
        self.recent.back().is_none_or(|last| now.saturating_duration_since(last.over) >= PAUSE)
    }

    /// Whether somebody talks into this device right now.
    pub(super) fn hears(&self, remote: &str) -> bool {
        self.listening && self.remote == remote
    }

    fn stop_caption(&mut self) {
        if let Some(task) = self.caption.take() {
            task.abort();
        }
    }
}

impl State {
    /// Show the song that has just begun, unless this question is also about
    /// another page.
    pub(super) fn song_started(&mut self, view: &str) {
        if !self.voice.open.as_ref().is_some_and(|open| open.shown) {
            self.view(view).song_started();
        }
    }

    /// The conversation is over, and the page below it is seen again.
    fn close_overlay(&mut self) {
        self.overlay = None;
        // Somebody is still there.
        let view = self.voice.view.clone();
        self.view(&view).used = Instant::now();
    }
}

impl Core {
    pub(super) fn on_voice(&self, address: &str, event: Event) {
        if event != Event::Started && self.state.lock().voice.remote != address {
            return;
        }
        match event {
            Event::Started => {
                self.listen(address);
                self.prepare();
            }
            Event::Partial(pcm) => self.caption(pcm),
            Event::Complete(pcm) => self.answer_recording(pcm),
            Event::Aborted => self.stop_listening(),
            Event::Ready | Event::Command(_) => {}
        }
    }

    fn overlay(&self, title: &'static str, user: impl Into<String>, reply: impl Into<String>) {
        self.state.lock().overlay = Some(Overlay { title, user: user.into(), reply: reply.into() });
        self.touch();
    }

    /// Change the answer part of a running conversation.
    pub(super) fn set_reply(&self, reply: &str) {
        let changed = match &mut self.state.lock().overlay {
            Some(o) if o.reply != reply => {
                o.reply = reply.to_string();
                true
            }
            _ => false,
        };
        if changed {
            self.touch();
        }
    }

    /// The voice key went down on a remote or a screen, or somebody typed
    /// something. It also interrupts a running answer.
    fn listen(&self, from: &str) {
        {
            let s = &mut *self.state.lock();
            let view = match s.config.screen(from) {
                Some(_) if s.views.contains_key(from) => from.to_string(),
                Some(_) => SHARED.to_string(),
                None => s.led(),
            };
            let v = &mut s.voice;
            // Whoever interrupts an answer often corrects it.
            self.keep_later(v.close(&s.config, true));
            v.begun = Some(Instant::now());
            (v.remote, v.view) = (from.to_string(), view);
            v.generation += 1;
            v.listening = true;
            v.answering = false;
            v.config = Some(s.config.clone());
            v.stop_caption();
            if let Some(task) = v.answer.take() {
                task.abort();
            }
        }
        self.player.interact(true);
        self.overlay("正在听", LISTENING, "");
    }

    /// Get ready while the user is still speaking.
    fn prepare(&self) {
        let Some(me) = self.me.upgrade() else { return };
        let Some(config) = self.state.lock().voice.config.clone() else { return };
        if let Err(missing) = config.chosen(Role::Asr).and(config.chosen(Role::Chat)) {
            // Nobody should talk for nothing.
            return self.overlay(TROUBLE, "", missing.to_string());
        }
        self.read_ahead(config.clone());
        tokio::spawn(async move { me.ai.load(&config, Role::Asr).await });
    }

    /// Give the model what was said before while the user is still speaking.
    /// Then only the new words are left to read when they arrive. A service
    /// that takes money for it only gets what is really asked.
    fn read_ahead(&self, config: Arc<Config>) {
        let Some(me) = self.me.upgrade().filter(|_| config.own_chat()) else { return };
        let (facts, parts) = self.recall(&config);
        let talk = self.talk(&config, facts, parts);
        let ahead = &mut self.state.lock().voice.ahead;
        if ahead.as_ref().is_some_and(|known| known.talk == talk && !known.task.is_finished()) {
            return;
        }
        let (read, reading) = watch::channel(());
        let what = talk.clone();
        let task = tokio::spawn(async move {
            me.ai.read_ahead(&config, &what).await;
            drop(read);
        });
        if let Some(old) = ahead.replace(Ahead { talk, task: task.abort_handle(), reading }) {
            old.task.abort();
        }
    }

    /// A question that arrives while the server is still reading has to wait
    /// for that, or else it would read the same twice at the same time.
    async fn finish_reading(&self) {
        let begin = Instant::now();
        let reading = self.state.lock().voice.ahead.as_ref().map(|ahead| ahead.reading.clone());
        if let Some(mut reading) = reading {
            let _ = reading.changed().await;
            self.debug.add(|| json!({"ahead_ms": begin.elapsed().as_millis() as u64}));
        }
    }

    fn stop_listening(&self) {
        let idle = {
            let s = &mut *self.state.lock();
            let v = &mut s.voice;
            v.listening = false;
            v.config = None;
            v.generation += 1;
            v.stop_caption();
            let idle = !v.answering;
            if idle {
                s.close_overlay();
            }
            idle
        };
        if idle {
            self.player.interact(false);
            self.touch();
        }
    }

    /// Show what was said so far.
    fn caption(&self, pcm: Vec<u8>) {
        let Some(me) = self.me.upgrade() else { return };
        let mut s = self.state.lock();
        let config = s.voice.config.clone().unwrap_or_else(|| s.config.clone());
        let busy = s.voice.caption.as_ref().is_some_and(|task| !task.is_finished());
        if !config.shows_captions() || s.voice.answering || busy {
            return;
        }
        let generation = s.voice.generation;
        let task = tokio::spawn(async move {
            let heard = Loudness::of(&pcm);
            let recording = Arc::new(wav(&raise(pcm, heard)));
            let Ok(text) = me.ai.transcribe(&config, &recording, 12).await else { return };
            let mut s = me.state.lock();
            if s.voice.listening
                && s.voice.generation == generation
                && let Some(o) = &mut s.overlay
            {
                o.user = text;
                drop(s);
                me.touch();
            }
        });
        s.voice.caption = Some(task.abort_handle());
    }

    fn answer_recording(&self, pcm: Vec<u8>) {
        let mut s = self.state.lock();
        s.voice.listening = false;
        s.voice.stop_caption();
        drop(s);
        let heard = Loudness::of(&pcm);
        let decibels = Loudness::decibels;
        let (speech, peak) = (decibels(heard.speech), decibels(heard.peak));
        info!("录音 {:.1} 秒，说话 {speech:.0} dB，最响 {peak:.0} dB", heard.seconds);
        self.start_answer(Question::Sound(Arc::new(wav(&raise(pcm, heard)))));
    }

    /// Answer a typed question like a spoken one.
    pub fn ask(&self, text: &str) -> Res<()> {
        let text = text.trim();
        if text.is_empty() || chars(text) > 500 {
            return input("请输入要问的内容，最多 500 字。");
        }
        self.begin(Question::Text(text.to_string()))
    }

    /// Ask one of the user's own addresses, for example by a key.
    pub(super) fn run_endpoint(&self, id: &str) -> Res<()> {
        let query = self.queries.find(id).ok_or_else(|| Fail::Input("这个接口已经被删除。".into()))?;
        if !query.is_simple() {
            return input(format!("“{}”需要先说明要查什么，不能直接用按键触发。", query.name));
        }
        self.begin(Question::Endpoint(Box::new(query)))
    }

    // ------------------------------------------------- what is being done

    /// The conversation goes on. If somebody interrupts it, the next question
    /// gets to know what was done and what was not.
    pub(super) fn note(&self, part: Part) {
        if let Some(open) = &mut self.state.lock().voice.open {
            open.exchange.parts.push(part);
        }
    }

    /// What came of a call of the present step.
    pub(super) fn note_result(&self, at: usize, result: &str) {
        let s = &mut *self.state.lock();
        let step = s.voice.open.as_mut().and_then(|open| open.exchange.parts.last_mut());
        if let Some(Part::Called(calls, _)) = step
            && let Some((_, known)) = calls.get_mut(at)
        {
            *known = result.to_string();
        }
    }

    /// The page that was just opened is what the user wants to see.
    pub(super) fn note_page(&self) {
        if let Some(open) = &mut self.state.lock().voice.open {
            open.shown = true;
        }
    }

    /// The user has to agree to this call first. The next thing the user says
    /// may be the answer.
    pub(super) fn ask_first(&self, call: &Call) {
        let asked = &mut self.state.lock().voice.asked;
        asked.retain(|(known, _)| known != call);
        asked.push((call.clone(), Instant::now()));
    }

    /// Forget what was said, because the user has cleared it.
    pub(super) fn forget_talk(&self) {
        let v = &mut self.state.lock().voice;
        v.recent.clear();
        v.answered = Default::default();
        if let Some(ahead) = v.ahead.take() {
            ahead.task.abort();
        }
    }

    pub(super) fn repeat_answer(&self) -> Res<()> {
        let nothing = self.state.lock().voice.answered.1.is_empty();
        if nothing { Ok(()) } else { self.begin(Question::Again) }
    }

    /// Say what an application has to say, unless somebody is talking.
    pub(super) fn announce(&self, name: String, text: String) {
        let busy = {
            let v = &self.state.lock().voice;
            v.listening || v.answering
        };
        if !busy && !text.trim().is_empty() {
            let _ = self.begin(Question::News(name, text));
        }
    }

    fn begin(&self, question: Question) -> Res<()> {
        if self.state.lock().voice.listening {
            return input("正在听语音，请稍后再试。");
        }
        self.listen("");
        self.state.lock().voice.listening = false;
        self.start_answer(question);
        Ok(())
    }

    /// Be quiet at once.
    pub(super) fn stop_talking(&self) {
        {
            let s = &mut *self.state.lock();
            if !s.voice.answering {
                return;
            }
            s.voice.generation += 1;
            s.voice.answering = false;
            if let Some(task) = s.voice.answer.take() {
                task.abort();
            }
            self.keep_later(s.voice.close(&s.config, true));
            s.close_overlay();
        }
        self.player.interact(false);
        self.touch();
    }

    fn start_answer(&self, question: Question) {
        let Some(me) = self.me.upgrade() else { return };
        let mut s = self.state.lock();
        let config = s.voice.config.take().unwrap_or_else(|| s.config.clone());
        if s.voice.answering {
            return;
        }
        s.voice.answering = true;
        s.voice.generation += 1;
        let generation = s.voice.generation;
        let task = tokio::spawn(async move {
            me.converse(config, question).await;
            let idle = {
                let s = &mut *me.state.lock();
                if s.voice.generation != generation {
                    return;
                }
                s.voice.answering = false;
                if !s.voice.listening {
                    s.close_overlay();
                }
                !s.voice.listening
            };
            if idle {
                me.player.interact(false);
            }
            me.touch();
        });
        s.voice.answer = Some(task.abort_handle());
    }

    async fn converse(&self, config: Arc<Config>, question: Question) {
        let started = Instant::now();
        if let Err(e) = self.try_converse(config, question, started).await {
            warn!("语音处理失败：{e}");
            let open = {
                let s = &mut *self.state.lock();
                if let Some(open) = &mut s.voice.open {
                    (open.exchange.answer, open.exchange.unanswered) = (e.to_string(), true);
                }
                s.voice.close(&s.config, false)
            };
            self.keep(open).await;
            self.overlay(TROUBLE, "", e.to_string());
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
    }

    /// What the user wanted to be remembered, and the conversation so far: the
    /// present one with everything that was done, and before that the words of
    /// earlier ones. From question to question something is only added to it.
    fn recall(&self, config: &Config) -> (String, Vec<Part>) {
        let (parts, since) = {
            let v = &self.state.lock().voice;
            match v.recent.front().filter(|_| !v.is_over(v.begun.unwrap_or_else(Instant::now))) {
                Some(first) => (v.recent.iter().flat_map(|exchange| exchange.parts.clone()).collect(), first.time),
                None => (Vec::new(), i64::MAX),
            }
        };
        if !config.memory_enabled || !self.config().memory_enabled {
            return (String::new(), parts);
        }
        let Ok(all) = self.memory.all() else {
            warn!("无法读取对话记忆，本轮继续正常对话。");
            return (String::new(), parts);
        };
        let now = crate::localtime::now();
        // A small model loses the question in a long context.
        let local = (config.local_context as usize / 2).saturating_sub(2500);
        let budget = if config.online_chat() { config.memory_chars } else { config.memory_chars.min(local) };
        let known = memory::for_model(&all, since, config.memory_turns, budget);
        let older = known.turns.iter().flat_map(|turn| {
            let time = recall::moment(turn.at, &now);
            let time = if time.is_empty() { time } else { format!("（{time}）") };
            [Part::User(time, turn.transcript.clone()), Part::Said(turn.reply.clone())]
        });
        let parts = older.chain(parts).collect();
        let facts: Vec<String> = known.facts.iter().map(|fact| format!("{} {fact}", fact_id(fact))).collect();
        let facts = if facts.is_empty() { "没有".into() } else { facts.join("；") };
        (format!("用户让你记住的事（前面是编号）：{facts}。"), parts)
    }

    async fn try_converse(&self, config: Arc<Config>, question: Question, started: Instant) -> Res<()> {
        let epoch = self.memory_epoch();
        let asks = matches!(question, Question::Text(_) | Question::Sound(_));
        if asks {
            config.chosen(Role::Chat)?;
        }
        let words = match &question {
            Question::Text(text) => text.clone(),
            Question::Endpoint(query) => query.name.clone(),
            Question::Again => self.state.lock().voice.answered.0.clone(),
            Question::News(name, _) => name.clone(),
            Question::Sound(recording) => {
                self.recognising();
                self.ai.transcribe(&config, recording, 30).await?
            }
        };
        if asks {
            self.debug.begin(&words, started.elapsed());
        }
        self.overlay("正在思考", words.clone(), "正在处理…");
        let (facts, mut parts) = if asks { self.recall(&config) } else { Default::default() };
        let mut moment = String::new();
        if asks {
            // Other programs change the volume as well.
            let _ = self.loudness(None).await;
            moment = self.moment(&config);
        }
        let allowed = {
            let s = &mut *self.state.lock();
            if !matches!(question, Question::Again | Question::News(..)) {
                let begun = s.voice.begun.unwrap_or_else(Instant::now);
                let exchange = Exchange::new(begun, moment, words.clone());
                parts.extend(exchange.parts.iter().cloned());
                let memory = (asks && config.memory_enabled && s.config.memory_enabled).then_some(epoch);
                s.voice.open = Some(Open { exchange, shown: false, memory });
            }
            let asked = if asks { std::mem::take(&mut s.voice.asked) } else { Vec::new() };
            asked.into_iter().filter(|(_, at)| at.elapsed() < AGREEING).map(|(call, _)| call).collect()
        };
        if asks {
            self.finish_reading().await;
        }
        let (voice, spoken) = mpsc::channel(32);
        // Speaking starts with the first sentence while the rest of the answer
        // is still being written.
        let answer = async {
            let result = match &question {
                Question::Again => {
                    let answer = self.state.lock().voice.answered.1.clone();
                    Ok(say(&voice, answer).await)
                }
                Question::News(_, text) => Ok(say(&voice, text.clone()).await),
                Question::Endpoint(query) => self.answer_endpoint(&config, query, &voice).await,
                _ => self.answer(Request { config: config.clone(), facts, parts, allowed }, &voice).await,
            };
            drop(voice);
            result
        };
        let (reply, delivered) = tokio::join!(answer, self.deliver(&config, &words, spoken));
        let reply = reply?;
        self.debug.add(|| json!({"answer": reply, "all_ms": started.elapsed().as_millis() as u64}));
        let open = {
            let s = &mut *self.state.lock();
            if let Some(open) = &mut s.voice.open {
                open.exchange.answer = reply.clone();
            }
            s.voice.close(&s.config, false)
        };
        self.keep(open).await;
        if let Err(e) = delivered {
            // The answer is worth reading even if it cannot be heard.
            warn!("语音播报失败：{e}");
            self.overlay("无法播报，请看文字", words, clip(&reply, PAGE));
            tokio::time::sleep(Duration::from_millis(2500 + 110 * chars(&reply).min(PAGE) as u64)).await;
        }
        Ok(())
    }

    /// Remember an exchange, unless the memory was cleared meanwhile.
    async fn keep(&self, open: Option<Open>) {
        let Some(Open { exchange, memory: Some(epoch), .. }) = open else { return };
        let _turn = self.memory_turn.lock().await;
        if self.memory_epoch() == epoch
            && self.config().memory_enabled
            && self.memory.append(&exchange.said, &exchange.answer, exchange.is_report()).is_err()
        {
            warn!("无法保存本轮对话记忆。");
        }
    }

    fn keep_later(&self, open: Option<Open>) {
        if let Some(me) = self.me.upgrade().filter(|_| open.is_some()) {
            tokio::spawn(async move { me.keep(open).await });
        }
    }

    /// Show that the recording is being turned into words. The caption of what
    /// was heard so far stays.
    fn recognising(&self) {
        let shown = {
            let s = self.state.lock();
            s.overlay.as_ref().map(|o| o.user.clone()).filter(|u| !u.is_empty() && u != LISTENING)
        };
        self.overlay("正在识别", shown.unwrap_or_else(|| "正在识别…".into()), "");
    }

    /// Speak sentences as they arrive and keep the panel at the right place.
    async fn deliver(&self, config: &Config, user: &str, mut spoken: mpsc::Receiver<String>) -> Res<()> {
        let speaking = Speaking::new(&self.ai, &self.audio, config, self.answer_place());
        // Each sentence with the second at which it is heard.
        let script: Mutex<Vec<(f64, String)>> = Mutex::default();
        let speak = async {
            let mut result = Ok(());
            while let Some(sentence) = spoken.recv().await {
                let first = script.lock().is_empty();
                script.lock().push((speaking.queued_seconds(), sentence.clone()));
                if let Some(open) = &mut self.state.lock().voice.open {
                    join(&mut open.exchange.answer, &sentence);
                }
                let (_, heard) = speaking.progress().await;
                let shown = page(&script.lock(), heard);
                if first {
                    self.overlay("正在回答", user, shown)
                } else {
                    self.set_reply(&shown)
                }
                if speaking.is_mute() {
                    // There is no voice that music could disturb.
                    self.player.interact(false);
                }
                if result.is_ok() {
                    result = speaking.say(&sentence).await;
                }
            }
            result?;
            if script.lock().is_empty() { Ok(()) } else { speaking.finish().await }
        };
        let follow = async {
            loop {
                tokio::time::sleep(Duration::from_millis(200)).await;
                let (_, heard) = speaking.progress().await;
                let shown = page(&script.lock(), heard);
                if !shown.is_empty() {
                    self.set_reply(&shown);
                }
            }
        };
        // The voice is needed as soon as there is a sentence.
        let load = self.ai.load(config, Role::Tts);
        tokio::select! {
            result = speak => result,
            _ = async { tokio::join!(load, follow) } => service("音箱播放失败。"),
        }
    }
}

/// The part of the answer that belongs to a moment of the speech.
fn page(script: &[(f64, String)], heard: f64) -> String {
    let current = script.partition_point(|(start, _)| *start <= heard + 0.05).saturating_sub(1);
    let mut pages: Vec<(usize, String)> = Vec::new();
    for (i, (_, sentence)) in script.iter().enumerate() {
        match pages.last_mut() {
            Some((_, page)) if chars(page) + chars(sentence) < PAGE => join(page, sentence),
            _ => pages.push((i, sentence.clone())),
        }
    }
    pages.into_iter().take_while(|(first, _)| *first <= current).last().map(|(_, page)| page).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A question for which a tool was used, asked so many seconds ago.
    fn exchange(said: &str, result: &str, ago: u64) -> Exchange {
        let begun = Instant::now() - Duration::from_secs(ago);
        let mut exchange = Exchange::new(begun, "（那时）".into(), said.into());
        let call = Call { tool: "quote".into(), arguments: None };
        exchange.parts.push(Part::Called(vec![(call, result.into())], "想一想".into()));
        exchange.answer = "好的。".into();
        exchange
    }

    #[test]
    fn a_pause_begins_a_new_conversation() {
        let (mut v, config) = (Voice::default(), Config::defaults());
        // Between the first two is a long pause, between the others is none.
        for (said, ago) in [("一", 2000), ("二", 1300), ("三", 750), ("四", 200)] {
            v.open = Some(Open { exchange: exchange(said, "", ago), shown: false, memory: None });
            v.close(&config, false);
            let last = v.recent.back_mut().unwrap();
            last.over = last.begun;
        }
        let said: String = v.recent.iter().map(|exchange| exchange.said.as_str()).collect();
        assert_eq!(said, "二三四", "however long it takes together");
        assert!(!v.is_over(Instant::now()) && v.is_over(Instant::now() + Duration::from_secs(500)));
        assert!(v.answered == ("四".into(), "好的。".into()) && Voice::default().is_over(Instant::now()));
    }

    #[test]
    fn a_long_conversation_loses_its_beginning() {
        let mut v = Voice::default();
        let talk = |v: &mut Voice, count: usize, result: &str, room: usize| {
            for _ in 0..count {
                v.recent.push_back(exchange("问", result, 0));
                v.make_room(room);
            }
            v.recent.len()
        };
        // Not one with every question, but many with one.
        assert_eq!((talk(&mut v, RECENT, "短", ROOM), talk(&mut v, 1, "短", ROOM)), (RECENT, LATEST));
        assert_eq!(talk(&mut v, 1, "短", ROOM), LATEST + 1);
        // Long results are cut first, except for the newest.
        let long = "很长".repeat(1000);
        v.recent.clear();
        assert_eq!(talk(&mut v, 3, &long, 6000), 3);
        let sizes: Vec<usize> = v.recent.iter().map(Exchange::size).collect();
        assert!(sizes[0] < 400 && sizes[1] < 400 && sizes[2] > 2000, "{sizes:?}");
        // The newest stays, even if there is no room for it alone.
        assert_eq!(talk(&mut v, 1, &long, 1000), 1);
        assert!(v.recent[0].size() > 2000);
    }

    #[test]
    fn an_interrupted_question_says_how_far_it_came() {
        let end = |parts: Vec<Part>, answer: &str| {
            let mut exchange = Exchange::new(Instant::now(), String::new(), "讲个故事".into());
            exchange.parts.extend(parts);
            exchange.answer = answer.into();
            exchange.end(true);
            (exchange.parts.last().unwrap().clone(), exchange.parts.len(), exchange.answer)
        };
        let said = |text: &str| Part::Said(text.into());
        assert_eq!(end(vec![], "").0, Part::Hint(Hint::Unanswered));
        assert_eq!(end(vec![], "从前，"), (said("从前…"), 2, "从前…".into()));
        // The model had written the end, but nobody has heard it.
        assert_eq!(end(vec![said("从前，有座山。")], "从前，"), (said("从前…"), 2, "从前…".into()));
        // What was done is done.
        assert_eq!(end(vec![Part::Finished], "已静音。"), (Part::Finished, 2, "已静音。…".into()));
    }

    #[test]
    fn pages_follow_the_speech() {
        let long = |c: &str| c.repeat(39) + "。";
        let script = vec![(0.0, long("一")), (5.0, long("二")), (10.0, long("三")), (15.0, long("四"))];
        assert_eq!(page(&script, 0.0), long("一") + &long("二"));
        assert_eq!(page(&script, 9.0), long("一") + &long("二"));
        assert_eq!(page(&script, 10.0), long("三") + &long("四"));
        assert_eq!(page(&script, 99.0), long("三") + &long("四"));
        assert_eq!(page(&[], 3.0), "");
        assert_eq!(page(&[(0.0, "好".into())], 0.0), "好");
    }
}
