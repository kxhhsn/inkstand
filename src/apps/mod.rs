//! Applications: pages for the screens that can be written, installed and
//! removed without changing this program. Each one is a folder with
//! `app.json`, `main.js` and an icon; `docs/apps.md` tells how to write one.
//!
//! An application runs once, whatever the number of screens that show it.

pub mod develop;
pub mod engine;
pub mod manifest;
pub mod network;
pub mod package;
pub mod store;
pub mod surface;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use log::{info, warn};
use parking_lot::Mutex;
use serde_json::{Map, Value, json};
use tokio::sync::oneshot;

use engine::{Drawn, Event, Folders, Running, Services, Shared, Spot, Talk};
use manifest::{Ability, FILE, Manifest};
use package::{ICONS, Package};

use crate::paths::Paths;
use crate::render::Panel;
use crate::render::canvas::{Gray, Rect};
use crate::util::{Fail, Res, input, service, write_json};

/// One that nobody sees ends after this time.
const REST: Duration = Duration::from_secs(120);
/// How long somebody waits for an answer, and for a key.
pub const ANSWER: Duration = Duration::from_secs(25);
const REACTION: Duration = Duration::from_millis(400);
const OPENING: Duration = Duration::from_millis(700);
/// Everything the user has given to one application.
const UPLOADS: u64 = 512 * 1024 * 1024;
const MOST_UPLOADS: usize = 500;

/// The pages that belong to this program. They stand beside the others.
pub struct BuiltIn {
    pub id: &'static str,
    pub name: &'static str,
    pub about: &'static str,
    /// The files of its icon, as in [`ICONS`].
    icon: [&'static [u8]; 2],
}

macro_rules! built_in {
    ($($id:literal, $name:literal, $about:literal;)*) => {
        [$(BuiltIn { id: $id, name: $name, about: $about, icon: [
            include_bytes!(concat!("../../assets/apps/", $id, ".svg")),
            include_bytes!(concat!("../../assets/apps/", $id, ".png")),
        ] }),*]
    };
}

pub static BUILT_IN: [BuiltIn; 5] = built_in! {
    "assets", "行情", "股票、指数、外汇与加密货币";
    "weather", "天气", "实况与十天预报";
    "music", "音乐", "本地音乐、电台与在线音源";
    "calendar", "日历", "月历与今天的日期";
    "clock", "时钟", "时间、天气与正在播放的歌曲";
};
/// Leads to all of them.
static ALL: [BuiltIn; 1] = built_in! { "apps", "应用", "全部应用"; };

pub fn built_in(id: &str) -> Option<&'static BuiltIn> {
    BUILT_IN.iter().find(|app| app.id == id)
}

/// A name that lives as long as the program, so that a page can carry it
/// around. There are never more of them than somebody has installed.
pub fn known(id: &str) -> &'static str {
    static NAMES: LazyLock<Mutex<HashSet<&'static str>>> = LazyLock::new(Mutex::default);
    let mut names = NAMES.lock();
    if let Some(name) = names.get(id) {
        return name;
    }
    let name: &'static str = Box::leak(id.to_string().into_boxed_str());
    names.insert(name);
    name
}

/// Where the picture of an application stands on a panel.
pub fn area(manifest: &Manifest, panel: Panel) -> Rect {
    let (w, h) = panel.size();
    match (manifest.on(panel).is_some_and(|stage| stage.fullscreen), panel) {
        (true, _) => Rect::new(0, 0, w as i32, h as i32),
        (false, Panel::Wide) => Rect::new(0, 84, w as i32, h as i32),
        (false, Panel::Note) => Rect::new(0, 42, w as i32, 274),
    }
}

/// Applications that somebody can see, and on which panels.
pub type Seen = BTreeMap<&'static str, Vec<Panel>>;
/// Applications with a card on the start page of a kind of screens, and how
/// large that is.
pub type Cards = HashSet<(&'static str, Panel, u16, u16)>;

/// An application that can be opened.
pub struct Installed {
    pub id: &'static str,
    pub manifest: Manifest,
    folder: PathBuf,
    /// Another one for every version, so that browsers fetch its icon anew.
    pub stamp: String,
    /// Somebody is just writing it: it lies outside and is watched.
    pub draft: bool,
}

struct Entry {
    running: Option<Running>,
    shared: Arc<Shared>,
    begun: Instant,
    /// When somebody last saw it or wanted something from it.
    used: Instant,
    seen: Vec<Panel>,
    talk: Option<Talk>,
}

pub struct Apps {
    folder: PathBuf,
    data: PathBuf,
    installed: Mutex<Vec<Arc<Installed>>>,
    entries: Mutex<HashMap<&'static str, Entry>>,
    icons: Mutex<HashMap<(&'static str, u32), Arc<Gray>>>,
    services: OnceLock<Services>,
    echo: AtomicBool,
    changed: Arc<dyn Fn() + Send + Sync>,
}

fn stamp(folder: &Path) -> String {
    let mut newest = SystemTime::UNIX_EPOCH;
    let mut folders = vec![folder.to_path_buf()];
    while let Some(next) = folders.pop() {
        for entry in fs::read_dir(next).into_iter().flatten().flatten() {
            let Ok(data) = entry.metadata() else { continue };
            if data.is_dir() {
                if !entry.file_name().to_string_lossy().starts_with('.') {
                    folders.push(entry.path());
                }
            } else {
                newest = newest.max(data.modified().unwrap_or(newest));
            }
        }
    }
    let since = newest.duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    format!("{:x}", since.as_millis())
}

fn open(folder: &Path, draft: bool) -> Res<Installed> {
    let data = fs::read(folder.join(FILE)).map_err(|_| Fail::Input(format!("{} 中没有 {FILE}。", folder.display())))?;
    let manifest = Manifest::read(&data)?;
    Ok(Installed { id: known(&manifest.id), manifest, folder: folder.into(), stamp: stamp(folder), draft })
}

impl Apps {
    pub fn new(paths: &Paths, changed: Arc<dyn Fn() + Send + Sync>) -> Self {
        let (folder, data) = (paths.file("apps"), paths.file("app-data"));
        let mut installed = Vec::new();
        for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !manifest::is_id(&name) {
                continue;
            }
            match open(&entry.path(), false) {
                Ok(app) if app.id == name => installed.push(Arc::new(app)),
                Ok(_) => warn!("应用文件夹 {name} 与其中的 id 不一致，已忽略。"),
                Err(e) => warn!("应用 {name} 无法使用：{e}"),
            }
        }
        installed.sort_by_key(|app| app.id);
        Self {
            folder,
            data,
            installed: Mutex::new(installed),
            entries: Mutex::default(),
            icons: Mutex::default(),
            services: OnceLock::new(),
            echo: AtomicBool::new(false),
            changed,
        }
    }

    /// What they need from the rest of the program, once that is there.
    pub fn serve(&self, services: Services) {
        let _ = self.services.set(services);
    }

    /// Print what they write into their logs, too.
    pub fn echo(&self, on: bool) {
        self.echo.store(on, Ordering::Relaxed);
    }

    pub fn list(&self) -> Vec<Arc<Installed>> {
        self.installed.lock().clone()
    }

    pub fn find(&self, id: &str) -> Option<Arc<Installed>> {
        self.installed.lock().iter().find(|app| app.id == id).cloned()
    }

    pub fn name(&self, id: &str) -> Option<String> {
        built_in(id).map(|app| app.name.to_string()).or_else(|| self.find(id).map(|app| app.manifest.name.clone()))
    }

    fn folders(&self, app: &Installed) -> Folders {
        Folders { program: app.folder.clone(), data: self.data.join(app.id) }
    }

    // ------------------------------------------------------ installation

    pub fn install(&self, data: &[u8]) -> Res<Arc<Installed>> {
        let package = Package::read(data)?;
        if let Some(trouble) = package.manifest.trouble() {
            return input(trouble);
        }
        if self.find(&package.manifest.id).is_some_and(|app| app.draft) {
            return input("正在从文件夹运行这个应用，不能同时安装。");
        }
        fs::create_dir_all(&self.folder).map_err(|e| Fail::Io(format!("应用保存失败：{e}")))?;
        self.end(&package.manifest.id);
        let place = package.install(&self.folder)?;
        let app = Arc::new(open(&place, false)?);
        info!("已安装应用“{}”{}", app.manifest.name, app.manifest.version);
        self.put(app.clone());
        Ok(app)
    }

    fn put(&self, app: Arc<Installed>) {
        let mut installed = self.installed.lock();
        installed.retain(|old| old.id != app.id);
        self.icons.lock().retain(|(id, _), _| *id != app.id);
        installed.push(app);
        installed.sort_by_key(|app| app.id);
        drop(installed);
        (self.changed)();
    }

    /// Remove it, and what it has kept as well if the user wants that.
    pub fn remove(&self, id: &str, everything: bool) -> Res<()> {
        let Some(app) = self.find(id) else { return input("没有安装这个应用。") };
        if app.draft {
            return input("这个应用正在从文件夹运行，退出开发模式后即消失。");
        }
        self.end(id);
        fs::remove_dir_all(&app.folder).map_err(|e| Fail::Io(format!("应用删除失败：{e}")))?;
        if everything && self.data.join(app.id).exists() {
            fs::remove_dir_all(self.data.join(app.id)).map_err(|e| Fail::Io(format!("应用数据删除失败：{e}")))?;
        }
        self.installed.lock().retain(|old| old.id != app.id);
        (self.changed)();
        Ok(())
    }

    /// Run an application from the folder in which somebody is writing it.
    pub fn draft(&self, folder: &Path) -> Res<Arc<Installed>> {
        // The same rules as for one that is installed.
        Package::from_folder(folder)?;
        let app = Arc::new(open(folder, true)?);
        self.end(app.id);
        self.put(app.clone());
        Ok(app)
    }

    /// Look whether something was changed there. Returns its name then.
    pub fn look_after_drafts(&self) -> Option<&'static str> {
        let app = self.installed.lock().iter().find(|app| app.draft && stamp(&app.folder) != app.stamp).cloned()?;
        match self.draft(&app.folder) {
            Ok(new) => info!("应用“{}”已重新载入。", new.manifest.name),
            Err(e) => {
                warn!("应用没有重新载入：{e}");
                // Not again until something else is changed.
                let same = Installed {
                    manifest: app.manifest.clone(),
                    folder: app.folder.clone(),
                    stamp: stamp(&app.folder),
                    ..*app
                };
                self.put(Arc::new(same));
            }
        }
        Some(app.id)
    }

    // ---------------------------------------------------------- pictures

    /// The icon in a size for the panels, black on white. `apps` is the one
    /// that leads to all of them.
    pub fn icon(&self, id: &str, size: u32) -> Option<Arc<Gray>> {
        let id = known(id);
        if let Some(icon) = self.icons.lock().get(&(id, size)) {
            return Some(icon.clone());
        }
        let data = self.icon_data(id, 1)?;
        let mut drawn = surface::Surface::default();
        drawn.begin(size as usize, size as usize, false);
        drawn.image(ICONS[1], (0, 0), (size as i32, size as i32), Default::default(), || Some(data)).then(|| {
            let icon = Arc::new(drawn.finish().0);
            self.icons.lock().insert((id, size), icon.clone());
            icon
        })
    }

    fn icon_data(&self, id: &str, kind: usize) -> Option<Vec<u8>> {
        match BUILT_IN.iter().chain(&ALL).find(|app| app.id == id) {
            Some(app) => Some(app.icon[kind].to_vec()),
            None => fs::read(self.find(id)?.folder.join(ICONS[kind])).ok(),
        }
    }

    /// The icon as a file, for the control page.
    pub fn icon_file(&self, id: &str) -> Option<(&'static str, Vec<u8>)> {
        ["image/svg+xml", "image/png"]
            .into_iter()
            .enumerate()
            .find_map(|(i, kind)| Some((kind, self.icon_data(id, i)?)))
    }

    /// A file of the page that an application has for its settings.
    pub fn page_file(&self, id: &str, name: &str) -> Option<Vec<u8>> {
        let app = self.find(id).filter(|_| package::is_name(name))?;
        fs::read(app.folder.join(name)).ok()
    }

    pub fn drawn(&self, id: &str, spot: Spot) -> Option<Drawn> {
        self.entries.lock().get(id)?.shared.picture(spot)
    }

    pub fn picture(&self, id: &str, spot: Spot) -> Option<Arc<Gray>> {
        self.drawn(id, spot).map(|(picture, _)| picture)
    }

    /// Wait a moment for the first picture of one that was just opened, so
    /// that a slow panel does not show an empty page before.
    pub async fn ready(&self, id: &str, spot: Spot) {
        let begin = Instant::now();
        while begin.elapsed() < OPENING {
            let young = self.entries.lock().get(id).is_none_or(|entry| entry.begun.elapsed() < OPENING);
            if !young || self.picture(id, spot).is_some() || self.trouble(id).is_some() || self.find(id).is_none() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    pub fn trouble(&self, id: &str) -> Option<String> {
        self.entries.lock().get(id)?.shared.trouble()
    }

    /// What it says about itself, for the assistant.
    pub fn status(&self, id: &str) -> String {
        self.entries.lock().get(id).map(|entry| entry.shared.status()).unwrap_or_default()
    }

    pub fn lines(&self, id: &str) -> Vec<String> {
        self.entries.lock().get(id).map(|entry| entry.shared.lines()).unwrap_or_default()
    }

    // --------------------------------------------------------------- life

    /// Tell an application something, and start it if it is not there.
    fn tell(&self, app: &Installed, event: Event) -> bool {
        let Some(services) = self.services.get() else { return false };
        let mut entries = self.entries.lock();
        let entry = entries.entry(app.id).or_insert_with(|| {
            let changed = self.changed.clone();
            let shared = Arc::new(Shared::new(Box::new(move || changed()), self.echo.load(Ordering::Relaxed)));
            Entry { running: None, shared, begun: Instant::now(), used: Instant::now(), seen: Vec::new(), talk: None }
        });
        entry.used = Instant::now();
        // One that has failed stays as it is until somebody starts it again.
        if entry.shared.trouble().is_some() {
            return false;
        }
        let running = entry.running.get_or_insert_with(|| {
            let settings = self.settings(app);
            let (manifest, folders) = (app.manifest.clone(), self.folders(app));
            Running::start(manifest, folders, settings, entry.shared.clone(), services.clone())
        });
        running.send(event)
    }

    fn end(&self, id: &str) {
        // It may be waiting for something at this moment that needs the others.
        let old = self.entries.lock().remove(id);
        drop(old);
    }

    /// Start it anew, for example after it has failed.
    pub fn restart(&self, id: &str) {
        let old = self.entries.lock().remove(id);
        let seen = old.map(|entry| entry.seen).unwrap_or_default();
        if let Some(app) = self.find(id) {
            self.show(&app, seen);
        }
        (self.changed)();
    }

    fn show(&self, app: &Installed, seen: Vec<Panel>) {
        let size = |panel: Panel| {
            let area = area(&app.manifest, panel);
            (panel, area.width() as usize, area.height() as usize)
        };
        self.tell(app, Event::Seen(seen.iter().map(|panel| size(*panel)).collect()));
        if let Some(entry) = self.entries.lock().get_mut(app.id) {
            entry.seen = seen;
        }
    }

    /// Who can be seen now, on which panels, and which cards on start pages.
    /// Only those that are switched `on` may run at all.
    pub fn watch(&self, seen: &Seen, cards: &Cards, on: impl Fn(&str) -> bool) {
        for app in self.list() {
            let mut now = seen.get(app.id).cloned().unwrap_or_default();
            now.retain(|panel| app.manifest.fits(*panel));
            let before = self.entries.lock().get(app.id).map(|entry| entry.seen.clone());
            if before.as_ref().is_none_or(|before| *before != now) && (!now.is_empty() || before.is_some()) {
                self.show(&app, now.clone());
            }
            let always = app.manifest.background && on(app.id);
            if always && before.is_none() && now.is_empty() {
                self.tell(&app, Event::Seen(Vec::new()));
            }
            let mut carded = false;
            let draws = |panel: Panel| app.manifest.on(panel).is_some_and(|stage| stage.card);
            for &(_, panel, w, h) in cards.iter().filter(|(id, panel, ..)| *id == app.id && draws(*panel)) {
                carded = true;
                if self.picture(app.id, Spot::Card(panel, w, h)).is_none() {
                    self.tell(&app, Event::Card(panel, w, h));
                }
            }
            let idle = self.entries.lock().get_mut(app.id).is_some_and(|entry| {
                if !now.is_empty() || carded || always {
                    entry.used = Instant::now();
                }
                entry.used.elapsed() > REST
            });
            if idle {
                self.end(app.id);
            }
        }
        // Whatever was removed meanwhile.
        let there: HashSet<&str> = self.list().iter().map(|app| app.id).collect();
        let gone: Vec<&str> = self.entries.lock().keys().copied().filter(|id| !there.contains(id)).collect();
        gone.into_iter().for_each(|id| self.end(id));
    }

    /// Which parts of the dashboard are used by those that run now.
    pub fn uses(&self, name: &str) -> bool {
        let running: Vec<&str> = self.entries.lock().keys().copied().collect();
        let uses =
            |app: &Arc<Installed>| running.contains(&app.id) && app.manifest.uses.iter().any(|used| used == name);
        self.list().iter().any(uses)
    }

    /// Whether it shows a conversation itself on this kind of screens. It gets
    /// to know the words then.
    pub fn talks(&self, id: &str, panel: Panel, words: Option<Talk>) -> bool {
        let shows = |app: &Arc<Installed>| app.manifest.on(panel).is_some_and(|stage| stage.talk);
        let Some(app) = self.find(id).filter(shows) else { return false };
        let news = self.entries.lock().get_mut(id).is_some_and(|entry| {
            let news = entry.talk != words;
            entry.talk.clone_from(&words);
            news
        });
        if news {
            self.tell(&app, Event::Talk(words));
        }
        self.trouble(id).is_none() && self.drawn(id, Spot::Page(panel)).is_some()
    }

    /// A new minute, for those that show the time.
    pub fn minute(&self) {
        for entry in self.entries.lock().values().filter(|entry| entry.shared.trouble().is_none()) {
            if let Some(running) = &entry.running {
                running.send(Event::Minute);
            }
        }
    }

    /// The one with this name, if it was made for a kind of screens.
    fn made_for(&self, id: &str, panel: Panel) -> Option<Arc<Installed>> {
        self.find(id).filter(|app| app.manifest.fits(panel))
    }

    pub fn key(&self, id: &str, panel: Panel, name: &'static str) {
        if let Some(app) = self.made_for(id, panel) {
            self.tell(&app, Event::Key(panel, name, None));
        }
    }

    /// Whether the application has used the key itself.
    pub async fn offer_key(&self, id: &str, panel: Panel, name: &'static str) -> bool {
        let Some(app) = self.made_for(id, panel) else { return false };
        let (sender, answer) = oneshot::channel();
        self.tell(&app, Event::Key(panel, name, Some(sender)))
            && matches!(tokio::time::timeout(REACTION, answer).await, Ok(Ok(true)))
    }

    pub fn touch(&self, id: &str, panel: Panel, x: i32, y: i32) {
        if let Some(app) = self.made_for(id, panel) {
            self.tell(&app, Event::Touch(panel, x, y));
        }
    }

    pub fn swipe(&self, id: &str, panel: Panel, direction: &'static str) {
        if let Some(app) = self.made_for(id, panel) {
            self.tell(&app, Event::Swipe(panel, direction));
        }
    }

    /// Let the assistant use one of its abilities.
    pub async fn use_tool(&self, id: &str, name: &str, values: &Map<String, Value>) -> Result<String, String> {
        let app = self.find(id).ok_or("没有安装这个应用。")?;
        let (sender, answer) = oneshot::channel();
        if !self.tell(&app, Event::Tool(name.into(), values.clone(), sender)) {
            return Err(format!("“{}”出错后已停止，需要重新启动。", app.manifest.name));
        }
        match tokio::time::timeout(ANSWER, answer).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(format!("“{}”没有完成这个操作。", app.manifest.name)),
            Err(_) => Err(format!("“{}”没有及时回答。", app.manifest.name)),
        }
    }

    // ------------------------------------------------- settings and files

    fn settings_file(&self, app: &Installed) -> PathBuf {
        self.data.join(app.id).join("settings.json")
    }

    /// The settings of an application, with what the user has changed.
    pub fn settings(&self, app: &Installed) -> Map<String, Value> {
        let kept = fs::read(self.settings_file(app)).ok();
        let kept: Map<String, Value> = kept.and_then(|data| serde_json::from_slice(&data).ok()).unwrap_or_default();
        let mut settings = app.manifest.usual();
        for setting in &app.manifest.settings {
            // A new version may not know what was chosen before.
            if let Some(value) = kept.get(&setting.key).and_then(|value| setting.accept(value).ok()) {
                settings.insert(setting.key.clone(), value);
            }
        }
        settings
    }

    /// The same for the control page, which never sees a secret.
    pub fn shown_settings(&self, app: &Installed) -> Map<String, Value> {
        let mut settings = self.settings(app);
        for setting in app.manifest.settings.iter().filter(|setting| setting.kind == "secret") {
            let known = settings.get(&setting.key).is_some_and(|value| value != "");
            settings.insert(setting.key.clone(), json!({"configured": known}));
        }
        settings
    }

    pub fn change_settings(&self, id: &str, changes: &Map<String, Value>) -> Res<()> {
        let Some(app) = self.find(id) else { return input("没有安装这个应用。") };
        let mut settings = self.settings(&app);
        for (key, value) in changes {
            let Some(setting) = app.manifest.settings.iter().find(|setting| setting.key == *key) else {
                return input("没有这项设置。");
            };
            settings.insert(key.clone(), setting.accept(value)?);
        }
        let file = self.settings_file(&app);
        let saved = fs::create_dir_all(self.data.join(app.id)).and_then(|()| write_json(&file, &settings));
        saved.map_err(|e| Fail::Io(format!("设置保存失败：{e}")))?;
        self.news(&app);
        Ok(())
    }

    /// Its settings or files are different now.
    fn news(&self, app: &Installed) {
        if self.entries.lock().get(app.id).is_some_and(|entry| entry.running.is_some()) {
            self.tell(app, Event::Changed(self.settings(app)));
        }
        (self.changed)();
    }

    pub fn uploads(&self, id: &str) -> Vec<(String, u64)> {
        self.find(id).map(|app| engine::uploads(&self.folders(&app).uploads())).unwrap_or_default()
    }

    pub fn upload(&self, id: &str, name: &str, data: &[u8]) -> Res<()> {
        let Some(app) = self.find(id) else { return input("没有安装这个应用。") };
        if !package::is_name(name) || name.contains('/') || crate::util::chars(name) > 80 {
            return input("文件名过长，或含有不能使用的字符。");
        }
        let folder = self.folders(&app).uploads();
        let there = engine::uploads(&folder);
        let used: u64 = there.iter().filter(|(other, _)| other != name).map(|(_, size)| size).sum();
        if used + data.len() as u64 > UPLOADS || there.len() >= MOST_UPLOADS {
            return input("这个应用的文件已达到上限（512 MB 或 500 个），请先删除一些。");
        }
        let saved = fs::create_dir_all(&folder).and_then(|()| fs::write(folder.join(name), data));
        saved.map_err(|e| Fail::Io(format!("文件保存失败：{e}")))?;
        self.news(&app);
        Ok(())
    }

    /// The content of one of them.
    pub fn uploaded(&self, id: &str, name: &str) -> Option<Vec<u8>> {
        let app = self.find(id).filter(|_| package::is_name(name) && !name.contains('/'))?;
        fs::read(self.folders(&app).uploads().join(name)).ok()
    }

    pub fn delete_upload(&self, id: &str, name: &str) -> Res<()> {
        let Some(app) = self.find(id) else { return input("没有安装这个应用。") };
        if !package::is_name(name) || name.contains('/') {
            return input("文件名无效。");
        }
        if fs::remove_file(self.folders(&app).uploads().join(name)).is_err() {
            return service("文件没有删除，可能已经不在了。");
        }
        self.news(&app);
        Ok(())
    }

    /// Everything the assistant can do with the applications.
    pub fn abilities(&self) -> Vec<(Arc<Installed>, Ability)> {
        let all = self.list();
        all.iter().flat_map(|app| app.manifest.tools.iter().map(|tool| (app.clone(), tool.clone()))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::package::tests::sample;
    use super::*;

    struct Desk {
        apps: Apps,
        said: Arc<Mutex<Vec<String>>>,
        _dir: tempfile::TempDir,
    }

    /// Needs a runtime, as in the program.
    fn desk() -> Desk {
        let dir = tempfile::tempdir().unwrap();
        let apps = Apps::new(&Paths::new(Some(dir.path().into())), Arc::new(|| {}));
        let said = Arc::new(Mutex::new(Vec::new()));
        let (words, left) = (said.clone(), said.clone());
        apps.serve(Services {
            runtime: tokio::runtime::Handle::current(),
            ask: Arc::new(|request| Box::pin(async move { Ok((200, format!("{} {}", request.method, request.url))) })),
            say: Arc::new(move |_, text| words.lock().push(text)),
            facts: Arc::new(|uses| json!({"weather": {"temperature": uses.len()}})),
            exit: Arc::new(move |id| left.lock().push(format!("exit {id}"))),
        });
        Desk { apps, said, _dir: dir }
    }

    async fn until<T>(what: &str, mut test: impl FnMut() -> Option<T>) -> T {
        for _ in 0..300 {
            if let Some(found) = test() {
                return found;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("{what}");
    }

    impl Desk {
        fn look(&self, id: &'static str, panels: &[Panel]) {
            self.apps.watch(&Seen::from([(id, panels.to_vec())]), &Cards::new(), |_| true);
        }
    }

    fn black(picture: &Gray) -> usize {
        picture.px.iter().filter(|p| **p == 0).count()
    }

    const GAME: &str = "
        export default {
            start(app) { this.app = app; this.n = app.storage.get('n', 1); },
            draw(g) { g.rect(0, 0, 10 * this.n, 10); },
            key(name) { if (name === 'back') return this.n > 5; this.n++; this.app.storage.set('n', this.n); },
            touch(x, y) { this.n = x; },
            card(g) { g.rect(0, 0, g.width, g.height); },
            status() { return `Punkte ${this.n}`; },
            tools: { set({to}) { this.n = to; return `now ${to}`; }, async slow() { return 'done'; }, bad() { throw new Error('no'); } },
        };";

    #[tokio::test]
    async fn an_application_is_shown_and_used() {
        let d = desk();
        d.apps.install(&sample("game", json!({"screens": {"papers3": {"card": true}}}), GAME)).unwrap();
        let shown = |n: usize| {
            d.apps.picture("game", Spot::Page(Panel::Wide)).filter(|p| (p.w, p.h, black(p)) == (960, 456, n))
        };
        assert!(shown(100).is_none(), "nobody looks at it");
        d.look("game", &[Panel::Wide]);
        until("the first picture", || shown(100)).await;
        d.apps.key("game", Panel::Wide, "right");
        until("a key", || shown(200)).await;
        assert!(!d.apps.offer_key("game", Panel::Wide, "back").await, "it does not need that one");
        d.apps.touch("game", Panel::Wide, 6, 0);
        until("a touch", || shown(600)).await;
        assert!(d.apps.offer_key("game", Panel::Wide, "back").await);
        assert_eq!(d.apps.status("game"), "Punkte 6");
        // The assistant.
        let values = |v: Value| v.as_object().unwrap().clone();
        assert_eq!(d.apps.use_tool("game", "set", &values(json!({"to": 3}))).await, Ok("now 3".into()));
        assert_eq!(d.apps.use_tool("game", "slow", &values(json!({}))).await, Ok("done".into()));
        assert_eq!(d.apps.use_tool("game", "bad", &values(json!({}))).await, Err("no".into()));
        assert!(d.apps.use_tool("game", "none", &values(json!({}))).await.unwrap_err().contains("tools.none"));
        until("the picture after that", || shown(300)).await;
        // A card for the start page.
        d.apps.watch(&Seen::new(), &Cards::from([("game", Panel::Wide, 300, 100)]), |_| true);
        until("the card", || d.apps.picture("game", Spot::Card(Panel::Wide, 300, 100)).filter(|p| black(p) == 30_000))
            .await;
        // What it has kept is there after a new start.
        d.apps.restart("game");
        d.look("game", &[Panel::Wide]);
        until("what was kept", || shown(200)).await;
        // Without its data it begins anew.
        d.apps.remove("game", true).unwrap();
        d.apps.install(&sample("game", json!({}), GAME)).unwrap();
        d.look("game", &[Panel::Wide]);
        until("a new beginning", || shown(100)).await;
    }

    #[tokio::test]
    async fn timers_and_answers_from_the_network_go_on_by_themselves() {
        let d = desk();
        let main = "
            import { size } from './lib/size.js';
            let n = 0, text = '';
            export default class {
                constructor(app) { app.every(30, () => { n++; if (n === 3) app.say('three'); }); app.fetch('https://a.example/x', {method: 'post'}).then(r => { text = r.text(); }); }
                draw(g) { g.rect(0, 0, size * Math.min(n, 3), text === 'POST https://a.example/x' ? 20 : 10); }
            }";
        let mut files = vec![("lib/size.js".to_string(), b"export const size = 7;".to_vec())];
        let packed = Package::read(&sample("clockwork", json!({"network": ["a.example"]}), main)).unwrap();
        let dir = tempfile::tempdir().unwrap();
        packed.install(dir.path()).unwrap();
        for (name, data) in files.drain(..) {
            let file = dir.path().join("clockwork").join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, data).unwrap();
        }
        d.apps.draft(&dir.path().join("clockwork")).unwrap();
        d.look("clockwork", &[Panel::Wide]);
        let shown = |n: usize| d.apps.picture("clockwork", Spot::Page(Panel::Wide)).filter(|p| black(p) == n);
        until("the timer and the answer", || shown(21 * 20)).await;
        assert_eq!(*d.said.lock(), ["three"]);
        // Whoever writes it sees every change at once.
        assert_eq!(d.apps.look_after_drafts(), None);
        tokio::time::sleep(Duration::from_millis(20)).await;
        fs::write(dir.path().join("clockwork/lib/size.js"), "export const size = 9;").unwrap();
        assert_eq!(d.apps.look_after_drafts(), Some("clockwork"));
        d.look("clockwork", &[Panel::Wide]);
        until("the new version", || shown(27 * 20)).await;
    }

    /// It may be on a screen already when the program starts.
    #[tokio::test]
    async fn one_that_always_runs_is_drawn_whenever_somebody_sees_it() {
        let d = desk();
        let main = "export default { draw(g) { g.rect(0, 0, 3, 1); } }";
        for id in ["first", "later"] {
            d.apps.install(&sample(id, json!({"background": true}), main)).unwrap();
        }
        let picture = |id: &str| d.apps.picture(id, Spot::Page(Panel::Wide)).filter(|p| black(p) == 3);
        d.look("first", &[Panel::Wide]);
        until("the picture", || picture("first")).await;
        assert!(picture("later").is_none(), "nobody looks at that one");
        d.look("later", &[Panel::Wide]);
        until("the other one", || picture("later")).await;
    }

    #[tokio::test]
    async fn one_that_fails_says_why_and_can_be_started_again() {
        let d = desk();
        let cases = [
            ("syntax", "export default {", "SyntaxError"),
            ("nothing", "const a = 1;", "main.js has to export"),
            ("draw", "export default { draw(g) { g.missing(); } }", "main.js:1"),
            ("endless", "export default { draw(g) {}, start() { while (true) {} } }", "用时过长"),
            (
                "memory",
                "export default { draw(g) { const a = []; while (true) a.push(new Uint8Array(1 << 20)); } }",
                "",
            ),
            ("outside", "import '../../x.js'; export default { draw(g) {} }", "x.js"),
        ];
        for (id, main, _) in cases {
            d.apps.install(&sample(id, json!({}), main)).unwrap();
        }
        let all = cases.map(|(id, ..)| (known(id), vec![Panel::Wide]));
        d.apps.watch(&Seen::from(all), &Cards::new(), |_| true);
        for (id, _, why) in cases {
            for _ in 0..800 {
                if d.apps.trouble(id).is_some() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            let trouble = d.apps.trouble(id).unwrap_or_else(|| panic!("{id} goes on"));
            assert!(trouble.contains(why), "{id}: {trouble}");
            assert!(d.apps.lines(id).last().unwrap().contains(why));
        }
        assert!(d.apps.use_tool("draw", "x", &Map::new()).await.unwrap_err().contains("重新启动"));
        d.apps.restart("draw");
        until("it fails again", || d.apps.trouble("draw")).await;
    }

    #[tokio::test]
    async fn one_goes_on_after_something_that_went_wrong_in_between() {
        let d = desk();
        let main = "export default { n: 1, draw(g) { g.rect(0, 0, this.n, 1); }, async start() { await null; throw new Error('later'); },
            key(name) { this.n++; if (name === 'left') throw new Error('sudden'); console.warn('key', {name}); } }";
        d.apps.install(&sample("rough", json!({}), main)).unwrap();
        d.look("rough", &[Panel::Wide]);
        let shown = |n: usize| d.apps.picture("rough", Spot::Page(Panel::Wide)).filter(|p| black(p) == n);
        until("the picture", || shown(1)).await;
        for name in ["left", "left", "right"] {
            d.apps.key("rough", Panel::Wide, name);
        }
        until("all keys", || shown(4)).await;
        let lines = d.apps.lines("rough");
        assert!(lines[0].contains("✗ Error: later\n"), "{lines:?}");
        assert!(lines[1].contains("sudden") && lines[1].ends_with("（2 次）"), "{lines:?}");
        assert!(lines[2].ends_with("! key {\"name\":\"right\"}"), "{lines:?}");
        assert!(d.apps.trouble("rough").is_none() && lines.len() == 3);
    }

    #[tokio::test]
    async fn settings_and_files_reach_the_application() {
        let d = desk();
        let main = "export default { start(app) { this.app = app; }, changed() { this.new = true; },
            draw(g) { g.rect(0, 0, this.app.settings.width, this.new ? this.app.files.bytes('a.bin').length : 1); } }";
        let settings = json!([{"key": "width", "label": "宽", "type": "number", "default": 5, "min": 1, "max": 50},
            {"key": "code", "label": "密钥", "type": "secret"}]);
        let app = d.apps.install(&sample("files", json!({"settings": settings}), main)).unwrap();
        d.look("files", &[Panel::Wide]);
        let shown = |n: usize| d.apps.picture("files", Spot::Page(Panel::Wide)).filter(|p| black(p) == n);
        until("the usual settings", || shown(5)).await;
        d.apps.upload("files", "a.bin", &[1, 2, 3]).unwrap();
        until("a file", || shown(15)).await;
        let change = |v: Value| d.apps.change_settings("files", v.as_object().unwrap());
        change(json!({"width": 9, "code": "s3cret"})).unwrap();
        until("a setting", || shown(27)).await;
        assert!(change(json!({"width": 51})).is_err() && change(json!({"other": 1})).is_err());
        assert_eq!(json!(d.apps.shown_settings(&app)), json!({"width": 9, "code": {"configured": true}}));
        assert_eq!(d.apps.uploads("files"), [("a.bin".to_string(), 3)]);
        for bad in ["../a", "a/b", ".a", ""] {
            assert!(d.apps.upload("files", bad, &[1]).is_err(), "{bad}");
        }
        d.apps.delete_upload("files", "a.bin").unwrap();
        assert!(d.apps.delete_upload("files", "a.bin").is_err());
    }

    #[tokio::test]
    async fn a_conversation_and_the_dashboard_can_be_shown_by_an_application() {
        let d = desk();
        let main = "export default { start(app) { this.app = app; },
            draw(g) { const t = this.app.talk; g.rect(0, 0, t ? t.reply.length : 1, this.app.dashboard().weather.temperature); } }";
        d.apps
            .install(&sample(
                "pet",
                json!({"screens": {"papers3": {"talk": true}}, "uses": ["weather", "music"]}),
                main,
            ))
            .unwrap();
        d.apps.install(&sample("other", json!({}), main)).unwrap();
        d.look("pet", &[Panel::Wide]);
        let shown = |n: usize| d.apps.picture("pet", Spot::Page(Panel::Wide)).filter(|p| black(p) == n);
        until("the weather", || shown(2)).await;
        assert!(d.apps.uses("weather") && !d.apps.uses("quotes"));
        let words = |reply: &str| Some(["正在回答".to_string(), "你好".into(), reply.into()]);
        assert!(
            d.apps.talks("pet", Panel::Wide, words("12345")) && !d.apps.talks("other", Panel::Wide, words("12345"))
        );
        until("the answer", || shown(10)).await;
        d.apps.talks("pet", Panel::Wide, None);
        until("the end", || shown(2)).await;
    }

    #[test]
    fn names_are_kept_once() {
        assert!(std::ptr::eq(known("abc"), known(&String::from("abc"))));
        assert!(BUILT_IN.iter().all(|app| manifest::is_id(app.id)));
    }
}
