//! What happened in the latest questions, step by step, for somebody who looks
//! for a mistake. Nothing is kept unless the user has switched this on, and it
//! is gone when that is switched off or the program ends.

use std::collections::VecDeque;
use std::time::Duration;

use parking_lot::Mutex;
use serde_json::{Value, json};

const TURNS: usize = 20;

#[derive(Default)]
pub struct Debug(Mutex<Option<VecDeque<Value>>>);

impl Debug {
    pub fn is_on(&self) -> bool {
        self.0.lock().is_some()
    }

    pub fn switch(&self, on: bool) {
        let mut turns = self.0.lock();
        if on != turns.is_some() {
            *turns = on.then(VecDeque::new);
        }
    }

    /// Somebody asks something new, and it took a while to understand the words.
    pub(super) fn begin(&self, words: &str, heard: Duration) {
        if let Some(turns) = self.0.lock().as_mut() {
            turns.truncate(TURNS - 1);
            let time = crate::localtime::now().strftime("%H:%M:%S").to_string();
            turns.push_front(json!({"time": time, "words": words, "heard_ms": heard.as_millis() as u64, "steps": []}));
        }
    }

    pub(super) fn add(&self, step: impl FnOnce() -> Value) {
        let mut turns = self.0.lock();
        let turn = turns.as_mut().and_then(|turns| turns.front_mut());
        if let Some(Value::Array(steps)) = turn.map(|turn| &mut turn["steps"]) {
            steps.push(step());
        }
    }

    /// The latest questions first.
    pub fn turns(&self) -> Value {
        json!(self.0.lock().clone().unwrap_or_default())
    }
}
