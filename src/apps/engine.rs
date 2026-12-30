//! Runs an application: its JavaScript in an engine and on a thread of its
//! own, so that one that fails or never ends disturbs nobody else.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use futures_util::future::BoxFuture;
use log::warn;
use parking_lot::Mutex;
use rquickjs::convert::List;
use rquickjs::function::IntoArgs;
use rquickjs::loader::{ImportAttributes, Loader, Resolver};
use rquickjs::module::Declared;
use rquickjs::{
    CatchResultExt, CaughtError, Context, Ctx, Error, Exception, FromJs, Function, Module, Object, Persistent, Runtime,
    TypedArray, Value,
};
use serde_json::{Map, json};
use tokio::sync::oneshot;

use super::manifest::{MAIN, Manifest, file_of};
use super::package::is_name;
use super::surface::{self, As, Lettering, Surface};
use crate::localtime;
use crate::render::Panel;
use crate::render::canvas::{Gray, Rect};
use crate::render::text::{H, V};

const PRELUDE: &str = include_str!("prelude.js");
/// What one application may use.
const MEMORY: usize = 96 * 1024 * 1024;
const STACK: usize = 1024 * 1024;
/// How long it may work at a time. The start may have more to do.
const START: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 5 });
const WORK: Duration = Duration::from_secs(1);
/// Pictures follow each other no faster than this.
const FRAME: Duration = Duration::from_millis(40);
/// What it keeps is written at most this often.
const WRITE: Duration = Duration::from_secs(2);
const LARGEST_STORE: usize = 2 * 1024 * 1024;
const LINES: usize = 200;

/// The place of a picture: the page on a panel, or a card of the start page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Spot {
    Page(Panel),
    Card(Panel, u16, u16),
}

pub enum Event {
    /// The panels on which it can be seen now, and how large it is there.
    Seen(Vec<(Panel, usize, usize)>),
    Card(Panel, u16, u16),
    /// A key of a kind of screens. Whoever wants to know learns whether the
    /// application has used it.
    Key(Panel, &'static str, Option<oneshot::Sender<bool>>),
    Touch(Panel, i32, i32),
    Swipe(Panel, &'static str),
    /// A conversation with the assistant goes on or is over.
    Talk(Option<Talk>),
    Minute,
    /// The user has changed its settings or files.
    Changed(Map<String, serde_json::Value>),
    Tool(String, Map<String, serde_json::Value>, oneshot::Sender<Result<String, String>>),
    Fetched(u32, Fetched),
    Stop,
}

struct Line {
    time: String,
    text: String,
    times: u32,
}

/// The words of a conversation: what is going on, what the user has said, and
/// the answer.
pub type Talk = [String; 3];
/// A picture, and where it has more than black and white.
pub type Drawn = (Arc<Gray>, Option<Rect>);

/// What the rest of the program can see of it.
#[derive(Default)]
pub struct Shared {
    pictures: Mutex<HashMap<Spot, Drawn>>,
    /// Why it does not go on.
    trouble: Mutex<Option<String>>,
    lines: Mutex<VecDeque<Line>>,
    status: Mutex<String>,
    /// It has to end now, whatever it is doing.
    ending: AtomicBool,
    /// Its log is printed, too.
    echo: bool,
    changed: Option<Box<dyn Fn() + Send + Sync>>,
}

impl Shared {
    pub fn new(changed: Box<dyn Fn() + Send + Sync>, echo: bool) -> Self {
        Self { changed: Some(changed), echo, ..Self::default() }
    }

    pub fn picture(&self, spot: Spot) -> Option<Drawn> {
        self.pictures.lock().get(&spot).cloned()
    }

    pub fn trouble(&self) -> Option<String> {
        self.trouble.lock().clone()
    }

    pub fn status(&self) -> String {
        self.status.lock().clone()
    }

    pub fn lines(&self) -> Vec<String> {
        let line = |line: &Line| match line.times {
            1 => format!("{} {}", line.time, line.text),
            times => format!("{} {}（{times} 次）", line.time, line.text),
        };
        self.lines.lock().iter().map(line).collect()
    }

    fn tell(&self) {
        if let Some(changed) = &self.changed {
            changed();
        }
    }

    fn write_down(&self, level: &str, text: &str) {
        let now = localtime::now();
        let sign = match level {
            "error" => " ✗",
            "warn" => " !",
            _ => "",
        };
        let time = format!("{:02}:{:02}:{:02}{sign}", now.hour(), now.minute(), now.second());
        let mut lines = self.lines.lock();
        let text: String = text.chars().take(2000).collect();
        if self.echo {
            println!("{time} {text}");
        }
        // What repeats itself is counted instead of filling the log.
        if let Some(last) = lines.back_mut().filter(|last| last.text == text) {
            (last.time, last.times) = (time, last.times + 1);
            return;
        }
        if lines.len() >= LINES {
            lines.pop_front();
        }
        lines.push_back(Line { time, text, times: 1 });
    }
}

/// Status and body of an answer from the network, or why there is none.
pub type Fetched = Result<(u16, String), String>;
type Ask = dyn Fn(Request) -> BoxFuture<'static, Fetched> + Send + Sync;
/// Name of the application, and what it has to say.
type Say = dyn Fn(&str, String) + Send + Sync;
type Facts = dyn Fn(&[String]) -> serde_json::Value + Send + Sync;

/// What the engine needs from the rest of the program.
#[derive(Clone)]
pub struct Services {
    pub runtime: tokio::runtime::Handle,
    pub ask: Arc<Ask>,
    pub say: Arc<Say>,
    /// What the dashboard knows, of the things with these names.
    pub facts: Arc<Facts>,
    pub exit: Arc<dyn Fn(&str) + Send + Sync>,
}

/// Something the application wants from the network.
pub struct Request {
    pub hosts: Vec<String>,
    pub url: String,
    pub method: String,
    pub headers: String,
    pub body: Option<String>,
}

/// Where an application lies, and where it keeps its things.
#[derive(Clone, Debug)]
pub struct Folders {
    pub program: PathBuf,
    pub data: PathBuf,
}

impl Folders {
    pub fn uploads(&self) -> PathBuf {
        self.data.join("files")
    }

    fn store(&self) -> PathBuf {
        self.data.join("storage.json")
    }

    /// A file that the user has given to it, or one of its own.
    fn read(&self, name: &str) -> Option<Vec<u8>> {
        let there = |folder: PathBuf| fs::read(folder.join(name)).ok();
        is_name(name).then(|| there(self.uploads()).or_else(|| there(self.program.clone())))?
    }
}

pub struct Running {
    sender: Sender<Event>,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Running {
    pub fn start(
        manifest: Manifest, folders: Folders, settings: Map<String, serde_json::Value>, shared: Arc<Shared>,
        services: Services,
    ) -> Self {
        let (sender, events) = channel();
        let (me, mine) = (sender.clone(), shared.clone());
        let name = format!("app {}", manifest.id);
        let work = move || {
            let id = manifest.id.clone();
            let world = World::new(manifest, folders, mine.clone(), services, me);
            if let Err(Trouble { text, .. }) = world.live(&events, &settings)
                && !mine.ending.load(Ordering::Relaxed)
            {
                warn!("应用 {id} 已停止：{}", text.lines().next().unwrap_or(""));
                mine.write_down("error", &text);
                *mine.trouble.lock() = Some(text);
                mine.tell();
            }
            world.write(true);
        };
        // A thread that cannot be started is noticed by the missing picture.
        let started = std::thread::Builder::new().name(name).stack_size(4 * STACK).spawn(work);
        let thread = started.inspect_err(|e| warn!("应用没有启动：{e}")).ok();
        Self { sender, shared, thread }
    }

    /// False if it has ended.
    pub fn send(&self, event: Event) -> bool {
        self.sender.send(event).is_ok()
    }
}

impl Drop for Running {
    /// Whoever starts it again finds what it has kept, so this waits for it.
    fn drop(&mut self) {
        self.shared.ending.store(true, Ordering::Relaxed);
        let _ = self.sender.send(Event::Stop);
        let _ = self.thread.take().map(JoinHandle::join);
    }
}

/// Why something did not work, and whether that is the end.
struct Trouble {
    text: String,
    end: bool,
}

struct Timer {
    id: u32,
    due: Instant,
    every: Option<Duration>,
}

struct World {
    manifest: Manifest,
    folders: Folders,
    shared: Arc<Shared>,
    services: Services,
    sender: Sender<Event>,
    surface: RefCell<Surface>,
    timers: RefCell<Vec<Timer>>,
    /// What it wants to keep, until it is written, and when that was last.
    unsaved: RefCell<Option<String>>,
    written: Cell<Option<Instant>>,
    answers: RefCell<HashMap<u32, oneshot::Sender<Result<String, String>>>>,
    /// Promises that have failed so far and that nobody has looked after.
    failed: RefCell<Vec<(usize, String)>>,
    deadline: Cell<Instant>,
}

/// Finds the other files of an application that is written in several.
struct Files(PathBuf);

impl Resolver for Files {
    fn resolve<'js>(
        &mut self, _: &Ctx<'js>, base: &str, name: &str, _: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<String> {
        let folder = base.rsplit_once('/').map_or("", |(folder, _)| folder);
        let mut parts: Vec<&str> = folder.split('/').filter(|part| !part.is_empty()).collect();
        for part in name.split('/') {
            match part {
                "." | "" => {}
                ".." => drop(parts.pop()),
                part => parts.push(part),
            }
        }
        let found = parts.join("/");
        let good = name.starts_with('.') && is_name(&found) && self.0.join(&found).is_file();
        if good { Ok(found) } else { Err(Error::new_resolving(base, name)) }
    }
}

impl Loader for Files {
    fn load<'js>(
        &mut self, ctx: &Ctx<'js>, name: &str, _: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<Module<'js, Declared>> {
        let source = fs::read(self.0.join(name)).map_err(|_| Error::new_loading(name))?;
        Module::declare(ctx.clone(), name, source)
    }
}

/// An error as a browser shows it: what it is, and where it has happened.
fn describe(error: &CaughtError) -> String {
    match error {
        CaughtError::Exception(e) => {
            let name = e.as_object().get::<_, String>("name").unwrap_or_else(|_| "Error".into());
            let (message, stack) = (e.message().unwrap_or_default(), e.stack().unwrap_or_default());
            // Only the lines of the application help whoever has written it.
            let places = stack.lines().filter(|line| !line.contains("eval_script"));
            let lines: Vec<String> =
                [format!("{name}: {message}")].into_iter().chain(places.map(str::to_string)).collect();
            lines.join("\n").trim_end().to_string()
        }
        CaughtError::Value(value) => {
            let text = value.as_string().and_then(|text| text.to_string().ok());
            text.unwrap_or_else(|| format!("{value:?}"))
        }
        CaughtError::Error(e) => e.to_string(),
    }
}

fn whole(n: f64) -> i32 {
    n.round() as i32
}

fn points(numbers: &[f64]) -> Vec<(f32, f32)> {
    numbers.as_chunks::<2>().0.iter().map(|[x, y]| (*x as f32, *y as f32)).collect()
}

type Host = Persistent<Object<'static>>;

impl World {
    fn new(
        manifest: Manifest, folders: Folders, shared: Arc<Shared>, services: Services, sender: Sender<Event>,
    ) -> Rc<Self> {
        Rc::new(Self {
            manifest,
            folders,
            shared,
            services,
            sender,
            surface: RefCell::default(),
            timers: RefCell::default(),
            unsaved: RefCell::default(),
            written: Cell::new(None),
            answers: RefCell::default(),
            failed: RefCell::default(),
            deadline: Cell::new(Instant::now()),
        })
    }

    /// Start it and serve it until it is not needed any more.
    fn live(
        self: &Rc<Self>, events: &Receiver<Event>, settings: &Map<String, serde_json::Value>,
    ) -> Result<(), Trouble> {
        let fatal = |e: Error| Trouble { text: format!("无法启动 JavaScript：{e}"), end: true };
        let runtime = Runtime::new().map_err(fatal)?;
        runtime.set_memory_limit(MEMORY);
        runtime.set_max_stack_size(STACK);
        let me = self.clone();
        runtime.set_interrupt_handler(Some(Box::new(move || {
            me.shared.ending.load(Ordering::Relaxed) || Instant::now() > me.deadline.get()
        })));
        runtime.set_loader(Files(self.folders.program.clone()), Files(self.folders.program.clone()));
        let me = self.clone();
        runtime.set_host_promise_rejection_tracker(Some(Box::new(move |_, promise, reason, handled| {
            me.reject(&promise, &reason, handled);
        })));
        let context = Context::full(&runtime).map_err(fatal)?;
        self.deadline.set(Instant::now() + START);
        let side = context.with(|ctx| {
            let begin = self.begin(&ctx, settings).map(|side| Persistent::save(&ctx, side));
            begin.catch(&ctx).map_err(|e| self.explain(&describe(&e)))
        })?;
        let done = self.after(&context).and_then(|()| self.serve(&context, &side, events));
        // Values have to be gone before their engine is.
        context.with(|ctx| drop(side.restore(&ctx)));
        done
    }

    fn begin<'js>(
        self: &Rc<Self>, ctx: &Ctx<'js>, settings: &Map<String, serde_json::Value>,
    ) -> rquickjs::Result<Object<'js>> {
        let host = self.host(ctx)?;
        let make: Function = ctx.eval(PRELUDE)?;
        let side: Object = make.call((host,))?;
        let exported = self.load(ctx, MAIN)?;
        let stored = fs::read_to_string(self.folders.store()).ok();
        let stored = stored.filter(|text| serde_json::from_str::<Map<String, serde_json::Value>>(text).is_ok());
        let start: Function = side.get("start")?;
        start.call::<_, ()>((exported, stored.unwrap_or_else(|| "{}".into()), json!(settings).to_string()))?;
        let view: Function = side.get("view")?;
        for panel in Panel::ALL.into_iter().filter(|panel| self.manifest.fits(*panel)) {
            view.call::<_, ()>((panel.id(), self.load(ctx, &file_of(panel))?))?;
        }
        Ok(side)
    }

    /// What a file of the application exports. Another one may have loaded it
    /// before.
    fn load<'js>(&self, ctx: &Ctx<'js>, name: &str) -> rquickjs::Result<Value<'js>> {
        let promise = Module::import(ctx, format!("./{name}"))?;
        promise.finish::<Object>()?.get("default")
    }

    fn serve(&self, context: &Context, side: &Host, events: &Receiver<Event>) -> Result<(), Trouble> {
        let mut seen: Vec<(Panel, usize, usize)> = Vec::new();
        let mut cards: Vec<(Panel, u16, u16)> = Vec::new();
        let (mut drawn, mut dirty) = (Instant::now() - FRAME, false);
        loop {
            let active = !seen.is_empty() || self.manifest.background;
            let mut next = Instant::now() + Duration::from_secs(30);
            if active {
                next = self.timers.borrow().iter().map(|timer| timer.due).fold(next, Instant::min);
            }
            if dirty {
                next = next.min(drawn + FRAME);
            }
            if self.unsaved.borrow().is_some() {
                next = next.min(self.written.get().map_or(Instant::now(), |last| last + WRITE));
            }
            let event = match events.recv_timeout(next.saturating_duration_since(Instant::now())) {
                Ok(event) => Some(event),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            };
            self.deadline.set(Instant::now() + WORK);
            match event {
                Some(Event::Stop) => return Ok(()),
                Some(Event::Seen(now)) => {
                    if now != seen {
                        let names: Vec<&str> = now.iter().map(|(panel, ..)| panel.id()).collect();
                        self.event::<_, ()>(context, side, "seen", (names,))?;
                        self.shared.pictures.lock().retain(|spot, _| {
                            matches!(spot, Spot::Card(..)) || now.iter().any(|(panel, ..)| *spot == Spot::Page(*panel))
                        });
                        (seen, dirty) = (now, true);
                        // The first picture does not wait.
                        drawn = Instant::now() - FRAME;
                    }
                }
                Some(Event::Card(panel, w, h)) => {
                    if !cards.contains(&(panel, w, h)) {
                        cards.push((panel, w, h));
                    }
                    dirty = true;
                }
                Some(event) => {
                    self.handle(context, side, event)?;
                    dirty = true;
                }
                None => {}
            }
            if active {
                let now = Instant::now();
                let due: Vec<u32> = {
                    let mut timers = self.timers.borrow_mut();
                    let due = timers.iter().filter(|timer| timer.due <= now).map(|timer| timer.id).collect();
                    timers.retain(|timer| timer.due > now || timer.every.is_some());
                    for timer in timers.iter_mut().filter(|timer| timer.due <= now) {
                        // One that has missed some turns does not make up for them.
                        timer.due = now + timer.every.expect("others are gone");
                    }
                    due
                };
                for id in due {
                    self.event::<_, ()>(context, side, "fire", (id,))?;
                    dirty = true;
                }
            }
            self.after(context)?;
            if dirty && drawn.elapsed() >= FRAME {
                self.deadline.set(Instant::now() + WORK);
                self.draw(context, side, &seen, &cards)?;
                (drawn, dirty) = (Instant::now(), false);
            }
            self.write(false);
        }
    }

    /// What functions that go on later have left to do.
    fn after(&self, context: &Context) -> Result<(), Trouble> {
        while context.with(|ctx| ctx.drain_jobs()).is_err() {
            if Instant::now() > self.deadline.get() {
                return Err(self.explain("interrupted"));
            }
        }
        for (_, text) in self.failed.take() {
            self.shared.write_down("error", &text);
        }
        Ok(())
    }

    /// A promise has failed, or somebody looks after one that has.
    fn reject(&self, promise: &Value, reason: &Value, handled: bool) {
        // SAFETY: only the address is used, to know the promise again.
        let address = unsafe { promise.as_raw().u.ptr } as usize;
        let mut failed = self.failed.borrow_mut();
        failed.retain(|(other, _)| *other != address);
        if !handled {
            let error = reason.as_object().and_then(|e| Exception::from_object(e.clone()));
            let error = error.map_or_else(|| CaughtError::Value(reason.clone()), CaughtError::Exception);
            failed.push((address, describe(&error)));
        }
    }

    /// What went wrong, for whoever wrote the application.
    fn explain(&self, trouble: &str) -> Trouble {
        let end = |text: &str| Trouble { text: text.into(), end: true };
        if Instant::now() > self.deadline.get() || trouble.contains("interrupted") {
            return end("一次操作用时过长，已停止。请把耗时的工作分成几步，用 app.after 继续。");
        }
        if trouble.contains("out of memory") {
            return end("应用使用的内存超过 96 MB，已停止。");
        }
        Trouble { text: trouble.trim().to_string(), end: false }
    }

    fn call<A, R>(&self, context: &Context, side: &Host, name: &str, values: A) -> Result<R, Trouble>
    where
        A: for<'js> IntoArgs<'js>,
        R: for<'js> FromJs<'js>,
    {
        context.with(|ctx| {
            let result = (|| {
                let side = side.clone().restore(&ctx)?;
                side.get::<_, Function>(name)?.call::<_, R>(values)
            })();
            result.catch(&ctx).map_err(|e| self.explain(&describe(&e)))
        })
    }

    /// The same for something that has happened. An application goes on if
    /// that has gone wrong, as a web page does.
    fn event<A, R>(&self, context: &Context, side: &Host, name: &str, values: A) -> Result<R, Trouble>
    where
        A: for<'js> IntoArgs<'js>,
        R: for<'js> FromJs<'js> + Default,
    {
        match self.call(context, side, name, values) {
            Err(trouble) if !trouble.end => {
                self.shared.write_down("error", &trouble.text);
                Ok(R::default())
            }
            other => other,
        }
    }

    fn handle(&self, context: &Context, side: &Host, event: Event) -> Result<(), Trouble> {
        match event {
            Event::Key(panel, name, answer) => {
                let used: bool = self.event(context, side, "key", (panel.id(), name))?;
                if let Some(answer) = answer {
                    let _ = answer.send(used);
                }
                Ok(())
            }
            Event::Touch(panel, x, y) => self.event(context, side, "touch", (panel.id(), x, y)),
            Event::Swipe(panel, direction) => self.event(context, side, "swipe", (panel.id(), direction)),
            Event::Minute => self.event(context, side, "minute", ()),
            Event::Talk(words) => self.event(context, side, "talk", (words.map(|words| words.to_vec()),)),
            Event::Changed(settings) => {
                self.surface.borrow_mut().forget();
                self.event(context, side, "changed", (json!(settings).to_string(),))
            }
            Event::Tool(name, values, answer) => {
                let id = {
                    let mut answers = self.answers.borrow_mut();
                    // Whoever has given up waiting is forgotten.
                    answers.retain(|_, waiting| !waiting.is_closed());
                    let id = answers.keys().max().map_or(1, |last| last + 1);
                    answers.insert(id, answer);
                    id
                };
                self.event(context, side, "tool", (id, name, json!(values).to_string()))
            }
            Event::Fetched(id, result) => {
                let (status, body, trouble) = match result {
                    Ok((status, body)) => (status, body, None),
                    Err(trouble) => (0, String::new(), Some(trouble)),
                };
                self.event(context, side, "fetched", (id, status, body, trouble))
            }
            Event::Seen(_) | Event::Card(..) | Event::Stop => Ok(()),
        }
    }

    fn draw(
        &self, context: &Context, side: &Host, seen: &[(Panel, usize, usize)], cards: &[(Panel, u16, u16)],
    ) -> Result<(), Trouble> {
        let mut news = false;
        for &(panel, w, h) in seen {
            self.surface.borrow_mut().begin(w, h, panel.shades());
            self.call::<_, ()>(context, side, "draw", (panel.id(), w as u32, h as u32))?;
            news |= self.publish(Spot::Page(panel));
        }
        for &(panel, w, h) in cards {
            self.surface.borrow_mut().begin(w as usize, h as usize, false);
            if self.call(context, side, "card", (panel.id(), w, h))? {
                news |= self.publish(Spot::Card(panel, w, h));
            }
        }
        let status: String = self.event(context, side, "status", ())?;
        *self.shared.status.lock() = status.chars().take(300).collect();
        if news {
            self.shared.tell();
        }
        Ok(())
    }

    /// Whether it looks different from before.
    fn publish(&self, spot: Spot) -> bool {
        let (picture, shades) = self.surface.borrow_mut().finish();
        let mut pictures = self.shared.pictures.lock();
        if pictures.get(&spot).is_some_and(|old| *old.0 == picture && old.1 == shades) {
            return false;
        }
        pictures.insert(spot, (Arc::new(picture), shades));
        true
    }

    fn write(&self, now: bool) {
        let due = now || self.written.get().is_none_or(|last| last.elapsed() >= WRITE);
        if let Some(text) = self.unsaved.borrow_mut().take_if(|_| due) {
            self.written.set(Some(Instant::now()));
            let file = self.folders.store();
            let new = file.with_extension("new");
            let done = fs::create_dir_all(&self.folders.data)
                .and_then(|()| fs::write(&new, text))
                .and_then(|()| fs::rename(&new, &file));
            if let Err(e) = done {
                self.shared.write_down("error", &format!("数据没有保存：{e}"));
            }
        }
    }

    /// The functions of the program, which only `prelude.js` can see.
    fn host<'js>(self: &Rc<Self>, ctx: &Ctx<'js>) -> rquickjs::Result<Object<'js>> {
        let host = Object::new(ctx.clone())?;
        macro_rules! give {
            ($name:literal, |$me:ident $(, $value:ident: $kind:ty)*| $body:expr) => {{
                let $me = self.clone();
                host.set($name, Function::new(ctx.clone(), move |$($value: $kind),*| $body)?)?;
            }};
        }
        give!("clear", |me, shade: f64| me.surface.borrow_mut().clear(shade as f32));
        give!("text", |me, text: String, n: Vec<f64>| {
            let &[x, y, size, bold, across, down, shade, width] = &n[..] else { return 0 };
            let as_ = Lettering {
                size: size as u16,
                bold: bold != 0.0,
                across: [H::Left, H::Middle, H::Right][(across as usize).min(2)],
                down: [V::Ascender, V::Middle, V::Baseline][(down as usize).min(2)],
                shade: shade as f32,
                width: whole(width),
            };
            me.surface.borrow_mut().text(&text, (whole(x), whole(y)), as_)
        });
        give!("measure", |_me, text: String, size: f64, bold: bool| surface::measure(&text, size as u16, bold));
        give!("wrap", |_me, text: String, size: f64, bold: bool, width: f64, limit: f64| {
            surface::wrap(&text, size as u16, bold, whole(width), limit as usize)
        });
        give!("rect", |me, n: Vec<f64>| {
            if let &[x, y, w, h, radius, line, shade] = &n[..] {
                me.surface.borrow_mut().rect(
                    whole(x),
                    whole(y),
                    whole(w),
                    whole(h),
                    whole(radius),
                    whole(line),
                    shade as f32,
                );
            }
        });
        give!("circle", |me, n: Vec<f64>| {
            if let &[x, y, r, line, shade] = &n[..] {
                me.surface.borrow_mut().circle(x as f32, y as f32, r as f32, line as f32, shade as f32);
            }
        });
        give!("line", |me, n: Vec<f64>, width: f64, shade: f64| {
            me.surface.borrow_mut().line(&points(&n), width as f32, shade as f32);
        });
        give!("polygon", |me, n: Vec<f64>, shade: f64| me.surface.borrow_mut().polygon(&points(&n), shade as f32));
        give!("path", |me, d: String, n: Vec<f64>| {
            let &[x, y, scale, shade] = &n[..] else { return false };
            me.surface.borrow_mut().shape(&d, (x as f32, y as f32), scale as f32, shade as f32)
        });
        give!("image", |me, name: String, n: Vec<f64>| {
            let &[x, y, w, h, inverted, shaded] = &n[..] else { return false };
            let how = As { inverted: inverted != 0.0, shaded: shaded != 0.0 };
            let read = || me.folders.read(&name);
            me.surface.borrow_mut().image(&name, (whole(x), whole(y)), (whole(w), whole(h)), how, read)
        });
        give!("bitmap", |me, bits: TypedArray<'js, u8>, n: Vec<f64>| {
            // SAFETY: no JavaScript runs, and changes the array, while it is read.
            let bits = unsafe { bits.as_bytes() };
            if let (Some(bits), &[x, y, w, h, scale, offset, clear]) = (bits, &n[..]) {
                let bits = bits.get(offset.max(0.0) as usize..).unwrap_or_default();
                let (place, size) = ((whole(x), whole(y)), (whole(w), whole(h)));
                me.surface.borrow_mut().bitmap(bits, place, size, whole(scale), clear != 0.0);
            }
        });
        give!("timer", |me, id: u32, ms: f64, again: bool| {
            let wait = Duration::from_millis(ms.clamp(20.0, 86_400_000.0) as u64);
            let mut timers = me.timers.borrow_mut();
            if timers.len() < 500 {
                timers.push(Timer { id, due: Instant::now() + wait, every: again.then_some(wait) });
            }
        });
        give!("stop", |me, id: u32| me.timers.borrow_mut().retain(|timer| timer.id != id));
        let me = self.clone();
        let keep = move |ctx: Ctx<'js>, text: String| {
            if text.len() > LARGEST_STORE {
                return Err(Exception::throw_message(&ctx, "app.storage: there is room for 2 MB"));
            }
            *me.unsaved.borrow_mut() = Some(text);
            Ok(())
        };
        host.set("keep", Function::new(ctx.clone(), keep)?)?;
        give!("uploads", |me| {
            let files = uploads(&me.folders.uploads());
            files.into_iter().map(|(name, size)| List((name, size as f64))).collect::<Vec<_>>()
        });
        let missing = |ctx: &Ctx<'js>, name: &str| Exception::throw_message(ctx, &format!("there is no file {name}"));
        let me = self.clone();
        let read = move |ctx: Ctx<'js>, name: String| {
            let data = me.folders.read(&name).ok_or_else(|| missing(&ctx, &name))?;
            rquickjs::Result::Ok(String::from_utf8_lossy(&data).into_owned())
        };
        host.set("read", Function::new(ctx.clone(), read)?)?;
        let me = self.clone();
        let bytes = move |ctx: Ctx<'js>, name: String| {
            let data = me.folders.read(&name).ok_or_else(|| missing(&ctx, &name))?;
            TypedArray::<u8>::new(ctx, data)
        };
        host.set("bytes", Function::new(ctx.clone(), bytes)?)?;
        give!("size", |me, name: String| {
            let size = me.folders.read(&name).and_then(|data| surface::picture_size(&data));
            size.map(|(w, h)| vec![w, h])
        });
        give!("fetch", |me, id: u32, url: String, method: String, headers: String, body: Option<String>| {
            let request = Request { hosts: me.manifest.network.clone(), url, method, headers, body };
            let (work, sender) = ((me.services.ask)(request), me.sender.clone());
            me.services.runtime.spawn(async move {
                let _ = sender.send(Event::Fetched(id, work.await));
            });
        });
        give!("time", |_me| {
            let now = localtime::now();
            let weekday = now.weekday().to_monday_one_offset();
            [
                now.year() as i32,
                now.month() as i32,
                now.day() as i32,
                weekday as i32,
                now.hour() as i32,
                now.minute() as i32,
                now.second() as i32,
            ]
            .to_vec()
        });
        give!("say", |me, text: String| (me.services.say)(&me.manifest.id, text.chars().take(1000).collect()));
        give!("facts", |me| (me.services.facts)(&me.manifest.uses).to_string());
        give!("exit", |me| (me.services.exit)(&me.manifest.id));
        give!("log", |me, level: String, text: String| me.shared.write_down(&level, &text));
        give!("answer", |me, id: u32, good: bool, text: String| {
            if let Some(answer) = me.answers.borrow_mut().remove(&id) {
                let _ = answer.send(if good { Ok(text) } else { Err(text) });
            }
        });
        Ok(host)
    }
}

/// Name and size of what the user has given to an application.
pub fn uploads(folder: &Path) -> Vec<(String, u64)> {
    let mut files: Vec<(String, u64)> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let size = entry.metadata().ok().filter(|data| data.is_file())?.len();
            Some((entry.file_name().into_string().ok()?, size))
        })
        .collect();
    files.sort();
    files
}
