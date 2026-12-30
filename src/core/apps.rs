//! Applications on the screens: the page with all of them, who can be seen,
//! and what keys and touches mean there.

use std::sync::Arc;

use serde_json::{Value, json};

use super::cards::card_sizes;
use super::pages::{Page, SHARED, TOUCHED, View, start_of, start_panel};
use super::tools::{Origin, Tool};
use super::{Core, State};
use crate::apps::engine::{Services, Spot};
use crate::apps::{self, Apps, BUILT_IN, Cards, Installed, Seen, built_in, known, manifest, network};
use crate::config::{Config, Place, Tile};
use crate::remote::profiles::app;
use crate::render::Panel;
use crate::render::apps::places;
use crate::render::canvas::Rect;
use crate::render::pages::BAR;
use crate::render::scene::{AppPage, Card, Cover, ForecastDay, Launcher};
use crate::util::{Res, input};
use crate::{quotes, weather};

/// A touch that ends this far away is a swipe.
const SWIPE: i32 = 60;
/// One that begins here and goes to the right leaves an application that
/// fills the panel.
const SIDE: i32 = 60;

/// All applications in the order of the user, and whether they are used.
fn arranged(config: &Config, apps: &Apps) -> Vec<(&'static str, bool)> {
    let mut rest: Vec<&'static str> = BUILT_IN.iter().map(|app| app.id).collect();
    rest.extend(apps.list().iter().map(|app| app.id));
    let mut all = Vec::with_capacity(rest.len());
    for Place { id, on } in &config.apps {
        if let Some(at) = rest.iter().position(|known| known == id) {
            all.push((rest.remove(at), *on));
        }
    }
    all.extend(rest.into_iter().map(|id| (id, true)));
    all
}

impl State {
    /// What a view is shown on. The shared one is that of the main screen.
    pub(super) fn panel_of(&self, view: &str) -> Panel {
        if let Some(panel) = start_panel(view) {
            return panel;
        }
        let main = self.config.main_screen().map_or("", |screen| &screen.id);
        self.config.panel(if view == SHARED { main } else { view })
    }

    /// The applications that can be opened there.
    pub(super) fn openable(&self, apps: &Apps, view: &str) -> Vec<&'static str> {
        let panel = self.panel_of(view);
        let fits = |id: &str| built_in(id).is_some() || apps.find(id).is_some_and(|app| app.manifest.fits(panel));
        arranged(&self.config, apps).into_iter().filter(|(id, on)| *on && fits(id)).map(|(id, _)| id).collect()
    }

    /// Who can be seen at the moment. `viewers` look at the control page.
    pub(super) fn visible(&self, apps: &Apps, viewers: bool) -> (Seen, Cards) {
        let (mut seen, mut cards) = (Seen::new(), Cards::new());
        let mut look = |view: &str, page: Page, panel: Panel| {
            if let Page::App(id) = page {
                let panels = seen.entry(id).or_default();
                if !panels.contains(&panel) {
                    panels.push(panel);
                }
            }
            cards.extend(self.app_cards(view, apps, page, panel));
        };
        for screen in &self.config.screens {
            if self.screens.get(&screen.id).is_some_and(|seen| seen.online) {
                let view = if self.views.contains_key(&screen.id) { screen.id.as_str() } else { SHARED };
                look(view, self.seen(view).page, screen.panel());
            }
        }
        if viewers {
            for (name, view) in &self.views {
                look(name, view.page, self.panel_of(name));
            }
            for panel in Panel::ALL {
                look(&start_of(panel), Page::Home, panel);
            }
        }
        (seen, cards)
    }

    /// The cards on which applications draw, and how large those are.
    fn app_cards(&self, view: &str, apps: &Apps, page: Page, panel: Panel) -> Vec<(&'static str, Panel, u16, u16)> {
        if !matches!(page, Page::Home | Page::More) {
            return Vec::new();
        }
        let deck = self.deck(view, apps);
        let sizes = card_sizes(page, panel, deck.count(page));
        let drawn = |(tile, size): (&Tile, Option<(u16, u16)>)| {
            let (w, h) = size?;
            Some((known(app(&tile.kind)?), panel, w, h))
        };
        deck.on(page).iter().zip(sizes).filter_map(drawn).collect()
    }
}

/// The card of an application, or the one that leads to all of them.
pub(super) fn card(apps: &Apps, kind: &str, panel: Panel, size: Option<(u16, u16)>) -> Option<Card> {
    let id = if kind == "apps" { kind } else { app(kind)? };
    let icon = apps.icon(id, panel.icons().1);
    let picture = size.and_then(|(w, h)| apps.picture(id, Spot::Card(panel, w, h)));
    let name = if id == "apps" { Some("应用".into()) } else { apps.name(id) };
    Some(Card::App { name: name.unwrap_or_else(|| "应用".into()), icon: Cover(icon), picture: Cover(picture) })
}

impl Core {
    /// Give the applications what they may use of this program.
    pub(super) fn serve_apps(&self, runtime: tokio::runtime::Handle) {
        let http = self.http.clone();
        let (told, left, asked) = (self.me.clone(), self.me.clone(), self.me.clone());
        self.apps.serve(Services {
            runtime,
            ask: Arc::new(move |request| Box::pin(network::ask(http.clone(), request))),
            say: Arc::new(move |id, text| {
                if let Some(core) = told.upgrade() {
                    core.announce(core.apps.name(id).unwrap_or_default(), text);
                }
            }),
            facts: Arc::new(move |uses| asked.upgrade().map_or(Value::Null, |core| core.facts(uses))),
            exit: Arc::new(move |id| {
                if let Some(core) = left.upgrade() {
                    for view in core.state.lock().views.values_mut().filter(|view| view.page == Page::App(known(id))) {
                        view.back();
                    }
                    core.wake.notify_one();
                    core.touch();
                }
            }),
        });
    }

    /// What the dashboard shows of these things, for applications.
    fn facts(&self, uses: &[String]) -> Value {
        let uses = |name: &str| uses.iter().any(|used| used == name);
        let mut facts = json!({});
        if uses("music") {
            let music = self.player.snapshot();
            let line = music.lines.iter().find(|(_, now)| *now).map_or("", |(line, _)| line);
            facts["music"] = json!({"playing": music.playing, "title": music.title, "artist": music.artist,
                "album": music.album, "position": music.position, "duration": music.duration, "line": line});
        }
        let s = self.state.lock();
        if uses("weather") {
            let w = weather::scene(&s.config.cities, 0, &s.weathers);
            let day = |day: &ForecastDay| json!({"name": day.name, "text": day.label, "sky": day.sky, "high": day.high, "low": day.low, "rain": day.rain});
            facts["weather"] = json!({"city": w.city, "text": w.label, "sky": w.sky, "night": w.night,
                "temperature": w.temp, "high": w.high, "low": w.low, "rain": w.rain,
                "days": w.coming.iter().map(day).collect::<Vec<_>>()});
        }
        if uses("quotes") {
            let row = |(name, price, change)| json!({"name": name, "price": price, "change": change});
            facts["quotes"] = s.quotes.iter().map(quotes::row).map(row).collect();
        }
        facts
    }

    // ----------------------------------------------------- all of them

    pub(super) fn launcher(&self, s: &State, v: &View, view: &str, panel: Panel, choosing: bool) -> Launcher {
        let all = s.openable(&self.apps, view);
        let (_, room) = panel.grid();
        let at = v.app.min(all.len().saturating_sub(1));
        let (page, pages) = (at / room, all.len().div_ceil(room).max(1));
        let entry = |id: &&str| (self.apps.name(id).unwrap_or_default(), Cover(self.apps.icon(id, panel.icons().0)));
        let apps = all.iter().skip(page * room).take(room).map(entry).collect();
        Launcher { apps, focus: choosing.then_some(at % room), place: (page, pages) }
    }

    pub(super) fn move_to_app(&self, view: &str, action: &str) {
        let s = &mut *self.state.lock();
        let (count, panel) = (s.openable(&self.apps, view).len(), s.panel_of(view));
        let (columns, _) = panel.grid();
        let visible = !s.config.remotes.is_empty() || panel.keys();
        let v = s.view(view);
        // The first press only shows what is selected.
        if count == 0 || !visible && !v.uses_keys() {
            return;
        }
        let step = if !panel.keys() && matches!(action, "up" | "down") { columns } else { 1 };
        let at = v.app.min(count - 1);
        v.app = match action {
            "right" | "down" if at + step < count => at + step,
            // The last line may be shorter.
            "down" if at / columns < (count - 1) / columns => count - 1,
            "right" | "down" => at,
            _ => at.checked_sub(step).unwrap_or(at),
        };
    }

    /// Open the one that is selected.
    pub(super) fn choose_app(&self, view: &str) {
        let page = {
            let s = &mut *self.state.lock();
            let all = s.openable(&self.apps, view);
            let Some(id) = all.get(s.view(view).app.min(all.len().saturating_sub(1))) else { return };
            if built_in(id).is_some() { Page::named(id) } else { Page::App(id) }
        };
        self.open_from(view, page, Page::Apps);
    }

    /// Open one that was touched, or show other ones.
    pub(super) fn touch_apps(&self, view: &str, at: (i32, i32)) -> Option<&'static str> {
        let s = &mut *self.state.lock();
        let count = s.openable(&self.apps, view).len();
        let (_, room) = TOUCHED.grid();
        let (pages, v) = (count.div_ceil(room), s.view(view));
        let page = v.app.min(count.saturating_sub(1)) / room;
        let hit = |area: &Rect| area.contains(at.0, at.1);
        if pages > 1
            && let Some(button @ (0 | 2)) = BAR.iter().position(hit)
        {
            v.app = (page + if button == 2 { 1 } else { pages - 1 }) % pages * room;
            return None;
        }
        let index = page * room + places(TOUCHED, pages).iter().position(hit)?;
        (index < count).then(|| {
            v.app = index;
            "confirm"
        })
    }

    // --------------------------------------------------------- one of them

    pub(super) fn app_page(&self, id: &str, panel: Panel) -> AppPage {
        let Some(app) = self.apps.find(id) else {
            let message = ("没有安装这个应用".into(), "可以在控制台的“应用”中安装。".into());
            return AppPage { name: "应用".into(), message, ..Default::default() };
        };
        let name = app.manifest.name.clone();
        let Some(stage) = app.manifest.on(panel) else {
            let message = (name.clone(), "这个应用没有适配这块屏幕。".into());
            return AppPage { name, message, ..Default::default() };
        };
        let (drawn, message) = if let Some(trouble) = self.apps.trouble(id) {
            let why = trouble.lines().next().unwrap_or("").to_string();
            (None, ("应用已停止".into(), format!("{why}\n按确认键或点击这里重新启动。")))
        } else {
            (self.apps.drawn(id, Spot::Page(panel)), ("正在打开".into(), String::new()))
        };
        let (picture, shades) = drawn.map_or((None, None), |(picture, shades)| (Some(picture), shades));
        let (fullscreen, keys) = (stage.fullscreen, stage.keys.clone());
        AppPage { name, picture: Cover(picture), shades, fullscreen, message, keys }
    }

    /// Give a key to the application in front of the user. False if the key
    /// has its usual meaning there.
    pub(super) async fn app_key(&self, view: &str, id: &'static str, action: &str) -> bool {
        let panel = self.state.lock().panel_of(view);
        let key = match action {
            "up" => "up",
            "down" => "down",
            "left" => "left",
            "right" => "right",
            "confirm" => "ok",
            "menu" => "menu",
            "back" => "back",
            _ => return false,
        };
        let leaves = matches!(key, "menu" | "back");
        if self.apps.trouble(id).is_some() {
            if !leaves {
                self.apps.restart(id);
            }
            return !leaves;
        }
        if leaves {
            return self.apps.offer_key(id, panel, key).await;
        }
        self.apps.key(id, panel, key);
        true
    }

    /// The same for a touch, which may have ended somewhere else. Returns what
    /// it means if it is not for the application.
    pub(super) fn touch_app(&self, id: &str, at: (i32, i32), to: Option<(i32, i32)>) -> Option<&'static str> {
        let Some(app) = self.apps.find(id) else { return Some("") };
        let stage = app.manifest.on(TOUCHED).cloned().unwrap_or_default();
        let alone = stage.fullscreen && self.apps.picture(id, Spot::Page(TOUCHED)).is_some();
        let area = if alone { apps::area(&app.manifest, TOUCHED) } else { Rect::new(0, 84, 960, 540) };
        if !area.contains(at.0, at.1) {
            return Some("");
        }
        if self.apps.trouble(id).is_some() {
            self.apps.restart(id);
            return None;
        }
        let way = to.map(|to| (to.0 - at.0, to.1 - at.1)).filter(|(x, y)| x.abs().max(y.abs()) >= SWIPE);
        let direction = way.map(|(x, y)| match () {
            _ if x.abs() >= y.abs() => {
                if x > 0 {
                    "right"
                } else {
                    "left"
                }
            }
            _ => {
                if y > 0 {
                    "down"
                } else {
                    "up"
                }
            }
        });
        match direction {
            Some("right") if alone && at.0 < SIDE => return Some("back"),
            Some(direction) if stage.swipes => self.apps.swipe(id, TOUCHED, direction),
            _ => self.apps.touch(id, TOUCHED, at.0 - area.x0, at.1 - area.y0),
        }
        None
    }

    /// Whether a screen has to tell where a touch has ended.
    pub fn wants_swipes(&self, screen: &str) -> bool {
        let view = self.view_of(screen);
        let s = self.state.lock();
        let Page::App(id) = s.seen(&view).page else { return false };
        let far = |app: &apps::Installed| app.manifest.on(TOUCHED).is_some_and(|s| s.swipes || s.fullscreen);
        !s.talks_on(&view) && self.apps.find(id).is_some_and(|app| far(&app))
    }

    // ------------------------------------------------------- the assistant

    /// What the applications offer to the assistant.
    pub(super) fn app_tools(&self, config: &Config) -> Vec<Tool> {
        let one = |(app, ability): (Arc<Installed>, manifest::Ability)| {
            let name = format!("app_{}_{}", app.id.replace('-', "_"), ability.name);
            let title = if ability.title.is_empty() { ability.name.clone() } else { ability.title.clone() };
            let parameters = if ability.parameters.is_object() {
                ability.parameters.clone()
            } else {
                json!({"type": "object", "properties": {}, "additionalProperties": false})
            };
            Tool {
                permission: config.permission(&name),
                name,
                title: format!("{}：{title}", app.manifest.name),
                about: ability.description.clone(),
                parameters,
                changes: ability.changes,
                patience: apps::ANSWER,
                origin: Origin::App(app.id, ability.name.clone()),
            }
        };
        self.apps.abilities().into_iter().filter(|(app, _)| config.is_on(app.id)).map(one).collect()
    }

    /// The same for the control page.
    pub(super) fn app_abilities(&self) -> Vec<Value> {
        let config = self.config();
        let examples = self.apps.abilities().into_iter().filter(|(app, _)| config.is_on(app.id));
        let tools = self.app_tools(&config);
        let row = |(tool, (_, ability)): (Tool, (_, manifest::Ability))| {
            json!({"name": tool.name, "group": "apps", "title": tool.title, "example": ability.example,
                "changes": tool.changes, "usual": "run"})
        };
        tools.into_iter().zip(examples).map(row).collect()
    }

    /// Open an application by the name somebody has said.
    pub(super) fn show_app(&self, view: &str, name: &str) -> Res<String> {
        let ids = self.state.lock().openable(&self.apps, view);
        let all: Vec<(&str, String)> = ids.iter().filter_map(|id| Some((*id, self.apps.name(id)?))).collect();
        let same = |title: &str| title.eq_ignore_ascii_case(name) || crate::sound::alike(title, name);
        let Some((id, title)) = all.iter().find(|(id, title)| *id == name || same(title)) else {
            let there = self.apps.list();
            if let Some(app) = there.iter().find(|app| app.id == name || same(&app.manifest.name)) {
                self.can_open(view, app.id)?;
            }
            let known: Vec<&str> = all.iter().map(|(_, title)| title.as_str()).collect();
            return input(format!("没有应用“{name}”，现有：{}。", known.join("、")));
        };
        let page = if built_in(id).is_some() { Page::named(id) } else { Page::App(known(id)) };
        self.open_page(view, page);
        Ok(title.clone())
    }

    // ------------------------------------------------------- administration

    /// Whether an application can be opened there, and why not.
    pub(super) fn can_open(&self, view: &str, id: &str) -> Res<()> {
        let Some(name) = self.apps.name(id) else { return input("没有安装这个应用。") };
        // The built-in ones are made for all screens.
        let app = self.apps.find(id);
        let s = self.state.lock();
        if !s.config.is_on(id) {
            return input(format!("“{name}”没有启用，可以在控制台的“应用”中打开。"));
        }
        if app.is_some_and(|app| !app.manifest.fits(s.panel_of(view))) {
            return input(format!("“{name}”没有适配这块屏幕。"));
        }
        Ok(())
    }

    /// Every application as the control page shows it, in the order of the
    /// user.
    pub(super) fn apps_state(&self, config: &Config) -> Value {
        let row = |(id, on): (&'static str, bool)| {
            if let Some(app) = built_in(id) {
                return json!({"id": id, "name": app.name, "about": app.about, "on": on, "own": true,
                    "stamp": env!("CARGO_PKG_VERSION")});
            }
            let Some(app) = self.apps.find(id) else { return Value::Null };
            let m = &app.manifest;
            let trouble = self.apps.trouble(id).and_then(|text| text.lines().next().map(str::to_string));
            let cards = m.screens.iter().filter(|(_, stage)| stage.card).map(|(name, _)| name);
            json!({"id": id, "name": m.name, "about": m.description, "on": on, "own": false, "version": m.version,
                "author": m.author, "stamp": app.stamp, "draft": app.draft, "trouble": trouble,
                "screens": m.screens.keys().collect::<Vec<_>>(), "cards": cards.collect::<Vec<_>>()})
        };
        Value::Array(arranged(config, &self.apps).into_iter().map(row).filter(|row| !row.is_null()).collect())
    }

    /// Everything else about one that was installed.
    pub fn app_details(&self, id: &str) -> Res<Value> {
        let Some(app) = self.apps.find(id) else { return input("没有安装这个应用。") };
        let m = &app.manifest;
        let files = self.apps.uploads(id).into_iter().map(|(name, size)| json!({"name": name, "size": size}));
        let tools = m.tools.iter().map(|tool| json!({"title": tool.title, "example": tool.example}));
        Ok(json!({"id": id, "settings": m.settings, "values": self.apps.shown_settings(&app), "uploads": m.uploads,
            "files": files.collect::<Vec<_>>(), "page": m.page.is_some(), "network": m.network,
            "tools": tools.collect::<Vec<_>>(), "lines": self.apps.lines(id)}))
    }

    /// Install an application, or another version of it. Returns its name.
    pub fn install_app(&self, data: &[u8]) -> Res<String> {
        let app = self.apps.install(data)?;
        self.app_added(&app)?;
        Ok(app.id.into())
    }

    /// Run one from the folder in which somebody is writing it.
    pub fn draft_app(&self, folder: &std::path::Path) -> Res<String> {
        let app = self.apps.draft(folder)?;
        self.app_added(&app)?;
        Ok(app.id.into())
    }

    /// Whoever installs an application wants to use it. It stands at the end.
    fn app_added(&self, app: &Installed) -> Res<()> {
        self.arrange(|places| places.iter_mut().filter(|place| place.id == app.id).for_each(|place| place.on = true))?;
        self.wake.notify_one();
        Ok(())
    }

    fn arrange(&self, change: impl FnOnce(&mut Vec<Place>)) -> Res<()> {
        let config = self.config();
        let all = arranged(&config, &self.apps).into_iter();
        let mut all: Vec<Place> = all.map(|(id, on)| Place { id: id.into(), on }).collect();
        change(&mut all);
        if all == config.apps { Ok(()) } else { self.set_config(&json!({"apps": all})).map(drop) }
    }

    /// Remove an application, and with `everything` also what it has kept.
    pub fn remove_app(&self, id: &str, everything: bool) -> Res<()> {
        if self.apps.find(id).is_some_and(|app| !app.draft) {
            // One that is switched off is shown nowhere any more.
            self.arrange(|places| places.iter_mut().filter(|place| place.id == id).for_each(|place| place.on = false))?;
        }
        self.apps.remove(id, everything)?;
        self.arrange(|places| places.retain(|place| place.id != id))
    }

    /// Look now and then whether somebody has changed one that is being
    /// written.
    pub fn follow_drafts(&self) {
        if self.apps.look_after_drafts().is_some() {
            self.wake.notify_one();
        }
    }
}

/// What an application answers to a tool is data if it looks like it.
pub(super) fn answer(changes: bool, result: Result<String, String>) -> super::tools::Result {
    use super::tools::{Outcome, data};
    match result {
        Ok(text) if changes => Ok(match data(text) {
            Value::String(text) => Outcome::Done(text),
            data => Outcome::Changed(data),
        }),
        Ok(text) => Ok(Outcome::Found(data(text))),
        Err(text) => Err(crate::util::Trouble::before(crate::util::Fail::Service(text))),
    }
}
