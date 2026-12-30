//! From the words of the user to an answer.
//!
//! A model decides in steps: it uses tools, reads what really came of them and
//! goes on, until it talks. This part only carries that out and keeps to the
//! limits. What was meant, the model alone decides.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};
use tokio::sync::mpsc;

use super::Core;
use super::runner::{NOT_BEGUN, Runner, timed};
use super::tools::{self, Outcome, Tool};
use crate::ai::has_words;
use crate::ai::stream::{Sentences, join, plain, sentences};
use crate::ai::talk::{Call, Decision, Part, Talk};
use crate::config::{Config, Permission};
use crate::prompts::{self, Hint};
use crate::queries::{self, Query};
use crate::util::{Res, service};

/// Steps in which tools may be used, and how long new ones may begin.
const STEPS: usize = 8;
const TIME: Duration = Duration::from_secs(60);
/// How often a model may write something that makes no sense.
const MISTAKES: usize = 2;
const SPEECHLESS: &str = "对话模型没有给出可以使用的回答，请换个说法再试一次。";

/// Receives an answer sentence by sentence.
pub type Voice = mpsc::Sender<String>;

/// Something the user has said, and all that is needed to answer it.
pub struct Request {
    pub config: Arc<Config>,
    /// What the user wanted to be remembered.
    pub facts: String,
    /// The conversation up to these words.
    pub parts: Vec<Part>,
    /// Calls the user was asked about just now.
    pub allowed: Vec<Call>,
}

/// Say something that is complete already.
pub(super) async fn say(voice: &Voice, text: String) -> String {
    for sentence in sentences(&text) {
        let _ = voice.send(sentence).await;
    }
    text
}

impl Core {
    /// All that a model has to know: how to decide, what there is, and the
    /// conversation.
    pub(super) fn talk(&self, config: &Config, facts: String, parts: Vec<Part>) -> Talk {
        let (off, usable): (Vec<Tool>, Vec<Tool>) =
            self.tools(config).into_iter().partition(|tool| tool.permission == Permission::Off);
        let rules = format!("{}\n\n{}\n\n{}", config.prompt(), prompts::RULES, self.about(config, &off));
        let tools: Vec<_> = usable.iter().map(Tool::offer).collect();
        Talk { rules, facts, parts, closed: tools.is_empty(), tools }
    }

    /// Go on with a conversation. The next question needs it word for word.
    fn add(&self, talk: &mut Talk, part: Part) {
        self.note(part.clone());
        talk.parts.push(part);
    }

    /// Do what the user wants, say the answer and return it.
    pub(super) async fn answer(&self, r: Request, voice: &Voice) -> Res<String> {
        let begin = Instant::now();
        let mut runner = Runner::new(self, r.allowed);
        let mut talk = self.talk(&r.config, r.facts, r.parts);
        let (mut steps, mut mistakes, mut warned) = (0, 0, false);
        // What the user has heard already.
        let mut told = String::new();
        loop {
            if !talk.closed && (steps >= STEPS || begin.elapsed() > TIME || runner.goes_in_circles()) {
                talk.closed = true;
                self.add(&mut talk, Part::Hint(Hint::Close));
            }
            // Whoever begins to talk before any tool was used has to decide
            // once more, knowing that nothing was done.
            let check = !talk.closed && !runner.has_begun() && !warned;
            let decision = match self.think(&r.config, &talk, check, voice).await {
                Ok(decision) => decision,
                Err(e) if told.is_empty() => return Err(e),
                Err(e) => {
                    join(&mut told, &say(voice, format!("后面没有继续：{e}")).await);
                    return Ok(told);
                }
            };
            match decision {
                Decision::Say(text) => {
                    join(&mut told, &text);
                    self.note(Part::Said(text));
                    return Ok(told);
                }
                Decision::Began => {
                    warned = true;
                    self.add(&mut talk, Part::Hint(Hint::Nothing));
                }
                Decision::Act { calls, reasoning } => {
                    steps += 1;
                    // Somebody may interrupt this.
                    let begun = calls.iter().map(|call| (call.clone(), NOT_BEGUN.into())).collect();
                    self.note(Part::Called(begun, reasoning.clone()));
                    let results = runner.step(&calls).await;
                    self.debug.add(|| json!({"results": results, "ms": begin.elapsed().as_millis() as u64}));
                    talk.parts.push(Part::Called(calls.into_iter().zip(results).collect(), reasoning));
                    // What has really happened is told at once. The model then
                    // looks whether anything is left.
                    let news = runner.news();
                    if !news.is_empty() {
                        join(&mut told, &say(voice, news).await);
                        let hint = if runner.has_untold() { Hint::TellRest } else { Hint::Told };
                        self.add(&mut talk, Part::Hint(hint));
                    }
                }
                Decision::Finish if runner.is_told() => {
                    self.note(Part::Finished);
                    return Ok(told);
                }
                Decision::Finish if !talk.closed && runner.has_begun() => {
                    // Only the model can put into words what it has found, or
                    // why something did not work.
                    talk.closed = true;
                    self.add(&mut talk, Part::Hint(if runner.is_complete() { Hint::Tell } else { Hint::Close }));
                }
                nothing => {
                    mistakes += 1;
                    if mistakes > MISTAKES {
                        return if told.is_empty() { service(SPEECHLESS) } else { Ok(told) };
                    }
                    let hint = match nothing {
                        _ if talk.closed => {
                            // A request was not enough.
                            talk.tools.clear();
                            Hint::Close
                        }
                        Decision::Finish => Hint::Nothing,
                        _ => Hint::Unclear,
                    };
                    warned |= hint == Hint::Nothing;
                    self.add(&mut talk, Part::Hint(hint));
                }
            }
        }
    }

    /// Ask a model once, and say what it says while it is still writing.
    async fn think(&self, config: &Config, talk: &Talk, check: bool, voice: &Voice) -> Res<Decision> {
        let (words, mut pieces) = mpsc::channel(64);
        let asking = async move { self.ai.decide(config, talk, check, &words).await };
        let mut cutter = Sentences::default();
        let (mut held, mut spoke) = (None, false);
        let speaking = async {
            while let Some(piece) = pieces.recv().await {
                for sentence in cutter.push(&piece) {
                    // The last one waits. If calls follow, it must not be
                    // heard, because nothing was done yet.
                    if let Some(ready) = held.replace(sentence) {
                        spoke = true;
                        let _ = voice.send(ready).await;
                    }
                }
            }
        };
        let (result, ()) = tokio::join!(asking, speaking);
        let (decision, effort) = result.inspect_err(|e| self.debug.add(|| json!({"error": e.to_string()})))?;
        self.debug.add(|| json!({"decision": seen(&decision), "effort": effort}));
        let Decision::Say(text) = decision else { return Ok(decision) };
        let text = plain(&text).trim().to_string();
        if !has_words(&text) {
            return Ok(Decision::Unclear);
        }
        let rest: Vec<String> = held.into_iter().chain(cutter.finish()).collect();
        if !spoke && rest.is_empty() {
            return Ok(Decision::Say(say(voice, text).await));
        }
        for sentence in rest {
            let _ = voice.send(sentence).await;
        }
        Ok(Decision::Say(text))
    }

    /// Ask one of the user's own addresses for a key, and say what it answers.
    pub(super) async fn answer_endpoint(&self, config: &Config, query: &Query, voice: &Voice) -> Res<String> {
        let shown = self.begin_call(&Tool::address(query.clone()), None);
        let (answer, took) = timed(query.ask(&self.http, "", &Map::new())).await;
        let result = answer.clone().map(|answer| match answer {
            queries::Answer::Sentence(text) | queries::Answer::Data(text) => Outcome::Found(Value::String(text)),
        });
        self.show_call(shown, &result, &tools::told(&result, query.changes), false, took);
        let answer = answer.map_err(|trouble| trouble.reason)?;
        let (queries::Answer::Sentence(found) | queries::Answer::Data(found)) = &answer;
        // “那湿度呢” may be next.
        let call = Call { tool: query.alias(), arguments: Some(Map::new()) };
        self.note(Part::Called(vec![(call, found.clone())], String::new()));
        let data = match answer {
            queries::Answer::Sentence(text) => return Ok(say(voice, text).await),
            queries::Answer::Data(data) => data,
        };
        let moment = format!("（{}。）", prompts::now());
        let question = Part::User(moment, format!("{}。{}：\n{data}", query.name, prompts::RESULT));
        let talk = Talk { rules: prompts::TALK.into(), parts: vec![question], ..Default::default() };
        match self.think(config, &talk, false, voice).await? {
            Decision::Say(text) => Ok(text),
            _ => service(SPEECHLESS),
        }
    }
}

/// A decision for somebody who debugs.
fn seen(decision: &Decision) -> Value {
    match decision {
        Decision::Act { calls, .. } => {
            let calls: Vec<Value> = calls.iter().map(|c| json!({"tool": c.tool, "arguments": c.arguments})).collect();
            json!({"calls": calls})
        }
        Decision::Finish => json!({"finish": true}),
        Decision::Say(text) => json!({"say": text}),
        Decision::Began => json!({"began": true}),
        Decision::Unclear => json!({"unclear": true}),
    }
}
