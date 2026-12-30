//! Carries out what a model has decided, and keeps to the rules: what is
//! allowed, that nothing is done twice by mistake, and that whatever takes too
//! long is given up. It never looks at the words of the user.

use std::time::{Duration, Instant};

use futures_util::future::join_all;
use serde_json::{Map, Value};
use tokio::time::timeout;

use super::Core;
use super::tools::{self, Outcome, Result, Tool};
use crate::ai::talk::Call;
use crate::config::Permission;
use crate::util::{Fail, Trouble};

/// Tools in one step.
const CALLS: usize = 8;
/// How often a question may use the same tool to change something.
const TIMES: usize = 5;
/// Changes that were refused in a row; then the model goes in circles.
const CIRCLES: usize = 2;

const ASK: &str = "这个操作要先得到用户同意，还没有执行。请先问用户，等用户回答同意后再调用一次";
/// What the next question gets to know when somebody interrupts this one.
pub(super) const NOT_BEGUN: &str = r#"{"ok":false,"error":"用户打断了，没有执行","executed":"no"}"#;
const BROKEN_OFF: &str = r#"{"ok":false,"error":"用户打断了，不确定有没有执行","executed":"unknown"}"#;

pub(super) struct Runner<'a> {
    core: &'a Core,
    /// Calls the user was asked about in the answer before this question.
    allowed: Vec<Call>,
    log: Vec<Entry>,
    /// Where the last step begins.
    latest: usize,
    /// Whether it did all that it was meant to do.
    complete: bool,
    refused: usize,
}

struct Entry {
    call: Call,
    /// What it is about, see [`Tool::subject`].
    subject: Option<&'static str>,
    came: Came,
}

/// What came of a call.
#[derive(Clone, Debug, PartialEq)]
enum Came {
    /// Something was changed, and this says what.
    Report(String),
    /// Something was changed, or found out, and a model has to say it.
    Data {
        changed: bool,
    },
    /// Nothing has happened, because the model has to choose.
    Choice,
    Failed,
    /// Nobody knows whether it has happened.
    Unknown(String),
}

fn refuse(reason: impl Into<String>) -> Result {
    Err(Trouble::before(Fail::Input(reason.into())))
}

/// What comes of something, and how long it took.
pub(super) async fn timed<T>(work: impl Future<Output = T>) -> (T, Duration) {
    let begin = Instant::now();
    (work.await, begin.elapsed())
}

impl<'a> Runner<'a> {
    pub fn new(core: &'a Core, allowed: Vec<Call>) -> Self {
        Self { core, allowed, log: Vec::new(), latest: 0, complete: false, refused: 0 }
    }

    /// Whether any tool was used for this question.
    pub fn has_begun(&self) -> bool {
        !self.log.is_empty()
    }

    pub fn is_complete(&self) -> bool {
        self.complete
    }

    /// The model repeats itself, and has to talk now.
    pub fn goes_in_circles(&self) -> bool {
        self.refused >= CIRCLES
    }

    /// What the last step has changed, as sentences for the user.
    pub fn news(&self) -> String {
        let mut said: Vec<(&Entry, &str)> = Vec::new();
        for entry in &self.log[self.latest..] {
            if let Came::Report(text) = &entry.came {
                // Only the last volume and the last song are still true.
                let over = |old: &Entry| entry.subject.is_some() && old.subject == entry.subject;
                said.retain(|(old, known)| *known != text && !over(old));
                said.push((entry, text));
            }
        }
        said.into_iter().map(|(_, text)| text).collect()
    }

    /// Whether something was found or done that only a model can tell.
    pub fn has_untold(&self) -> bool {
        self.log.iter().any(|entry| matches!(entry.came, Came::Data { .. }))
    }

    /// Whether the sentences about the changes are all there is to say.
    pub fn is_told(&self) -> bool {
        self.has_begun() && self.log.iter().all(|e| matches!(e.came, Came::Report(_) | Came::Choice)) && self.complete
    }

    /// Carry out one step, and return what a model gets to read about each
    /// call. Lookups that follow one another run at the same time. Changes are
    /// made in their order, up to the first one that fails.
    pub async fn step(&mut self, calls: &[Call]) -> Vec<String> {
        let tools = self.core.tools(&self.core.config());
        let find = |call: &Call| tools.iter().find(|t| t.name == call.tool && t.permission != Permission::Off);
        let looks = |call: &Call| find(call).is_some_and(|tool| !tool.changes);
        self.latest = self.log.len();
        let (mut told, mut failed) = (Vec::new(), false);
        let shown = |call: &Call| find(call).map(|tool| self.core.begin_call(tool, call.arguments.as_ref()));
        let mut shown: Vec<_> = calls.iter().map(shown).collect();
        while told.len() < calls.len() {
            let at = told.len();
            let rest = calls[at..].iter().take(CALLS.saturating_sub(at));
            let together = rest.take_while(|call| looks(call)).count().max(1);
            let at_once = |result: Result| vec![(result, Duration::ZERO)];
            let results: Vec<(Result, Duration)> = match find(&calls[at]) {
                _ if at >= CALLS => at_once(refuse(format!("一步最多调用 {CALLS} 个工具，这个没有执行"))),
                None => at_once(refuse("没有这个工具")),
                Some(tool) if tool.changes => {
                    let twice = calls[..at].contains(&calls[at]);
                    match () {
                        // Then one yes is enough for the whole step.
                        _ if failed && self.needs_consent(tool, &calls[at]) => at_once(refuse(ASK)),
                        _ if failed => at_once(refuse("前面的操作没有成功，这个没有执行")),
                        _ if twice => at_once(refuse("同一步里已经有完全相同的操作，这个没有再执行")),
                        _ => vec![timed(self.change(tool, &calls[at], at)).await],
                    }
                }
                Some(_) => {
                    let all = calls[at..at + together].iter().filter_map(|call| Some((find(call)?, call)));
                    let asked: Vec<_> = all.map(|(tool, call)| (tool, self.check(tool, call))).collect();
                    let core = self.core;
                    let look = |(tool, given)| timed(async move { look(core, tool, given?).await });
                    join_all(asked.into_iter().map(look)).await
                }
            };
            for (result, took) in results {
                let call = &calls[told.len()];
                let tool = find(call);
                let changes = tool.is_some_and(|tool| tool.changes);
                failed |= changes && result.is_err();
                let text = tools::told(&result, changes);
                self.core.note_result(told.len(), &text);
                if let Some(shown) = shown[told.len()].take() {
                    let asked = result.as_ref().is_err_and(|trouble| trouble.reason.text() == ASK);
                    self.core.show_call(shown, &result, &text, asked, took);
                }
                told.push(text);
                let subject = tool.and_then(Tool::subject);
                self.log.push(Entry { call: call.clone(), subject, came: came(result, changes) });
            }
        }
        let good = |entry: &Entry| matches!(entry.came, Came::Report(_) | Came::Data { .. });
        self.complete = self.log[self.latest..].iter().all(good);
        told
    }

    /// Whether a call is allowed and makes sense.
    fn check<'b>(&mut self, tool: &Tool, call: &'b Call) -> std::result::Result<&'b Map<String, Value>, Trouble> {
        let refuse = |reason: String| Err(Trouble::before(Fail::Input(reason)));
        let Some(arguments) = &call.arguments else { return refuse("参数不是有效的 JSON 对象".into()) };
        if let Some(wrong) = tools::complaint(&tool.parameters, arguments) {
            return refuse(wrong);
        }
        if self.needs_consent(tool, call) {
            return refuse(ASK.into());
        }
        if let Some(known) = self.allowed.iter().position(|allowed| allowed == call) {
            self.allowed.remove(known);
        }
        Ok(arguments)
    }

    /// Whether the user has to agree first. If so, a yes will count for this
    /// call.
    fn needs_consent(&self, tool: &Tool, call: &Call) -> bool {
        let needed = tool.permission == Permission::Ask && !self.allowed.contains(call);
        if needed {
            self.core.ask_first(call);
        }
        needed
    }

    async fn change(&mut self, tool: &Tool, call: &Call, at: usize) -> Result {
        let before = |entry: &&Entry| entry.call.tool == call.tool;
        let unknown =
            self.log.iter().filter(before).filter(|entry| entry.call == *call).find_map(|entry| match &entry.came {
                Came::Unknown(reason) => Some(reason.clone()),
                _ => None,
            });
        if let Some(reason) = unknown {
            self.refused += 1;
            let again = format!("{reason}。这个操作刚才已经发出，没有再次执行，请先查询现在的状态");
            return Err(Trouble::after(Fail::Input(again)));
        }
        let done = |entry: &&Entry| matches!(entry.came, Came::Report(_) | Came::Data { changed: true });
        if self.log.iter().filter(before).filter(done).count() >= TIMES {
            self.refused += 1;
            return refuse(format!("这个工具在这一轮已经执行了 {TIMES} 次，没有再执行"));
        }
        let arguments = self.check(tool, call)?;
        self.refused = 0;
        self.core.note_result(at, BROKEN_OFF);
        let late = || Err(Trouble::after(Fail::Service("等待回应超时，不确定有没有执行".into())));
        timeout(tool.patience, self.core.use_tool(tool, arguments)).await.unwrap_or_else(|_| late())
    }
}

/// Look something up. A service that did not answer is asked once more, which
/// does no harm here.
async fn look(core: &Core, tool: &Tool, arguments: &Map<String, Value>) -> Result {
    let late = || Err(Trouble::before(Fail::Service("等待回应超时".into())));
    let ask = || async { timeout(tool.patience, core.use_tool(tool, arguments)).await.unwrap_or_else(|_| late()) };
    match ask().await {
        Err(_) if tool.is_remote() => ask().await,
        answer => answer,
    }
}

fn came(result: Result, changes: bool) -> Came {
    match result {
        Ok(Outcome::Done(report) | Outcome::Picked(report, _)) => Came::Report(report),
        Ok(Outcome::Changed(_)) => Came::Data { changed: true },
        Ok(Outcome::Found(_)) => Came::Data { changed: false },
        Ok(Outcome::Choose(_)) => Came::Choice,
        Err(trouble) if trouble.maybe_done && changes => Came::Unknown(trouble.reason.to_string()),
        Err(_) => Came::Failed,
    }
}
