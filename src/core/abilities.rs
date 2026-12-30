//! What the own tools of the assistant do. Each of them tells what is
//! different afterwards or what it has found, and never more than that.

use futures_util::future::join_all;
use jiff::ToSpan;
use jiff::civil::Date;
use serde_json::{Value, json};

use super::music::music_state;
use super::pages::Page;
use super::shelves::Shelf;
use super::tools::{Outcome, Result, Tool};
use super::{Ask, Core};
use crate::audio::VolumeKey;
use crate::config::{Config, Permission, Role};
use crate::memory::{Turn, fact_id};
use crate::music::online::Provider;
use crate::quotes::{self, Quote};
use crate::sources::{Kind, Source};
use crate::util::{Fail, Res, Trouble, input};
use crate::{dates, prompts, recall, weather};

const WEEKDAYS: [&str; 7] = ["星期一", "星期二", "星期三", "星期四", "星期五", "星期六", "星期日"];
/// Names of the user's own things that a model gets to know.
const NAMES: usize = 30;

fn not_done<T>(reason: impl Into<String>) -> std::result::Result<T, Trouble> {
    Err(Trouble::before(Fail::Input(reason.into())))
}

/// Pages a model can open: their names, what a key would do, and their titles.
const PAGES: [(&str, &str, &str); 9] = [
    ("home", "home", "首页"),
    ("weather", "open_weather", "天气"),
    ("forecast", "open_weather", "天气预报"),
    ("quotes", "open_assets", "行情"),
    ("music", "open_music", "音乐页面"),
    ("songs", "music_list", "歌单"),
    ("clock", "open_clock", "时钟"),
    ("calendar", "open_calendar", "日历"),
    ("apps", "open_apps", "全部应用"),
];

pub(super) fn page_title(page: &str) -> &'static str {
    PAGES.iter().find(|(name, ..)| *name == page).map_or("", |(_, _, title)| title)
}

fn weekday(date: Date) -> &'static str {
    WEEKDAYS[date.weekday().to_monday_zero_offset() as usize]
}

impl Core {
    // ------------------------------------------------------------ screens

    /// Open the page of a price, if the screens know it. Returns its name.
    async fn show_price(&self, view: &str, name: &str) -> Option<String> {
        if self.state.lock().quotes.is_empty() {
            self.load_quotes().await;
        }
        let label = {
            let s = &mut *self.state.lock();
            let quote = quotes::find(&s.quotes, name)?;
            let (symbol, label) = (quotes::symbol(quote).to_string(), quotes::row(quote).0);
            s.view(view).asset = s.quotes.iter().position(|q| quotes::symbol(q) == symbol)?;
            label
        };
        self.open_page(view, Page::Assets);
        Some(label)
    }

    /// The same for the weather of a city.
    fn show_city(&self, view: &str, name: &str) -> Option<String> {
        let config = self.config();
        let same = |c: &String| c == name || name.strip_suffix('市') == Some(c) || crate::sound::alike(c, name);
        let position = config.cities.iter().position(same)?;
        self.state.lock().view(view).city = position;
        self.open_page(view, Page::Weather);
        Some(config.cities[position].clone())
    }

    /// Open a page. `item` is a city, a price or a source of songs.
    pub(super) async fn show_page(&self, page: &str, item: &str) -> Res<String> {
        let view = self.state.lock().here();
        if page == "app" {
            let name = self.show_app(&view, item)?;
            self.note_page();
            self.touch();
            return Ok(format!("好的，已打开“{name}”。"));
        }
        let Some((_, action, title)) = PAGES.iter().copied().find(|(name, ..)| *name == page) else {
            return input("没有这个页面。");
        };
        if page == "songs" && !item.is_empty() {
            let shelf = Shelf::called(item).ok_or_else(|| Fail::Input(format!("没有音源“{item}”。")))?;
            return self.use_source(shelf.key());
        }
        let mut of = String::new();
        if !item.is_empty() && matches!(page, "weather" | "forecast" | "quotes") {
            let prices = page == "quotes";
            let shown = if prices { self.show_price(&view, item).await } else { self.show_city(&view, item) };
            let Some(name) = shown else {
                let s = self.state.lock();
                let known: Vec<String> =
                    if prices { s.quotes.iter().map(|q| quotes::row(q).0).collect() } else { s.config.cities.clone() };
                return input(format!("屏幕上没有“{item}”，现有：{}。可以在控制页面添加。", known.join("、")));
            };
            of = format!("{name}的");
        } else {
            self.action(&view, action, true).await?;
        }
        if action == "open_weather" {
            self.turn_forecast(&view, page == "forecast");
        }
        self.note_page();
        self.touch();
        Ok(format!("好的，已打开{of}{title}。"))
    }

    /// The same as a key of a remote.
    pub(super) async fn press_key(&self, key: &str) -> Result {
        let view = self.state.lock().here();
        self.action(&view, key, true).await?;
        self.note_page();
        Ok(Outcome::Done(format!("好的，屏幕现在显示{}。", self.shown_page())))
    }

    /// The page in front of the user, with the city or price on it.
    fn shown_page(&self) -> String {
        let s = self.state.lock();
        let v = s.seen(&s.here());
        match v.page {
            Page::Home => "首页".into(),
            Page::More => "首页的其他卡片".into(),
            Page::Apps => "全部应用".into(),
            Page::App(id) => {
                let (name, status) = (self.apps.name(id).unwrap_or_default(), self.apps.status(id));
                format!("应用“{name}”{}", if status.is_empty() { status } else { format!("（{status}）") })
            }
            Page::Clock => "时钟".into(),
            Page::Calendar => "日历".into(),
            Page::Music => "正在播放页".into(),
            Page::MusicList => "歌单".into(),
            Page::Weather => {
                let city = s.config.cities.get(v.city).map_or("", String::as_str);
                format!("{city}的天气{}", if v.shows_forecast() { "预报" } else { "" })
            }
            Page::Assets => s.quotes.get(v.asset).map_or("行情".into(), |q| format!("{}的行情", quotes::row(q).0)),
        }
    }

    /// Change how loud it is, and tell how loud that is.
    pub(super) async fn set_loudness(&self, change: &str, percent: Option<i64>) -> Result {
        let key = match (change, percent) {
            ("up", _) => VolumeKey::Up,
            ("down", _) => VolumeKey::Down,
            ("unmute", _) => VolumeKey::Unmute,
            // For a key this turns it on again.
            ("mute", _) if self.loudness(None).await.is_ok_and(|volume| volume.muted) => VolumeKey::Keep,
            ("mute", _) => VolumeKey::Mute,
            (_, Some(percent)) => VolumeKey::To(percent.clamp(0, 100) as u8),
            (_, None) => return not_done("缺少参数：percent"),
        };
        let mut volume = self.change_volume(key, true).await;
        // Whoever only says “louder” hardly hears five percent.
        if matches!(key, VolumeKey::Up | VolumeKey::Down) && volume.is_some() {
            volume = self.change_volume(key, true).await;
        }
        match volume {
            Some(volume) if volume.muted => Ok(Outcome::Done("已静音。".into())),
            Some(volume) => Ok(Outcome::Done(format!("音量 {}%。", volume.percent))),
            None => Err(Trouble::before(Fail::Service("无法调整音量，请检查系统的声音输出。".into()))),
        }
    }

    /// Hear the music on the NOTE4 or on this computer from now on.
    pub(super) fn move_music(&self, note: bool) -> Res<String> {
        let config = self.config();
        let id = config.screens.iter().find(|s| s.note.is_some()).map(|s| s.id.clone());
        let id = match (note, id) {
            (false, _) => String::new(),
            (true, Some(id)) => id,
            (true, None) => return input("还没有添加 NOTE4，可以在控制页面的“屏幕”中搜索并添加。"),
        };
        self.set_config(&json!({"music_screen": id}))?;
        Ok(format!("音乐改由{}播放。", if note { "NOTE4" } else { "电脑" }))
    }

    // ------------------------------------------------------ weather, prices

    /// The weather of a city, by the name the user has for it.
    async fn weather_report(&self, city: &str) -> Res<(weather::Report, String)> {
        let cities = self.config().cities.clone();
        // A recogniser writes 新化 for the 兴化 the user has in the list.
        let same =
            || cities.iter().find(|c| *c == city).or_else(|| cities.iter().find(|c| crate::sound::alike(c, city)));
        let own = if city.is_empty() { cities.first() } else { same() };
        let name = own.map_or_else(|| city.to_string(), String::clone);
        // What the screens show is recent enough most of the time.
        let known = self.state.lock().weathers.get(&name).and_then(|e| e.data.clone()).filter(|r| r.is_fresh());
        if let Some(report) = known {
            return Ok((report, name));
        }
        let report = weather::fetch(&self.http, &self.places, &self.sources, &self.config(), &name).await?;
        Ok((report, name))
    }

    pub(super) async fn tell_weather(&self, city: &str) -> Result {
        let (report, name) = self.weather_report(city).await?;
        Ok(Outcome::Found(weather::for_model(&report, &name)))
    }

    /// Ask a weather service about the first city, whether it is used or not.
    pub async fn try_weather(&self, source: &'static Source, access: &crate::sources::Access) -> Res<String> {
        let city = self.config().cities[0].clone();
        let place = self.places.find(&self.http, &city).await?;
        let started = std::time::Instant::now();
        let answer = weather::services::ask(&self.http, source, access, &place).await;
        let problem = answer.as_ref().err().map_or("", |e| e.0.as_str());
        self.sources.note(Kind::Weather, source.id, started, problem);
        let report = answer?;
        Ok(format!("{city}现在{}，{:.0}°，预报 {} 天。", report.condition, report.temp_c, report.days.len()))
    }

    /// Ask every service of a kind for something it must know.
    pub async fn try_sources(&self, kind: Kind) {
        let config = self.config();
        let all = self.sources.ready(kind).into_iter().map(|source| {
            let config = &config;
            async move {
                match kind {
                    Kind::Weather => drop(self.try_weather(source, &self.sources.access(source.id)).await),
                    _ => self.market(config).check(source).await,
                }
            }
        });
        join_all(all).await;
        self.touch();
    }

    /// Prices are not refreshed while nobody looks, so do it before answering.
    async fn fresh_quotes(&self) {
        let fresh = self.state.lock().asked.get(&Ask::Quotes).is_some_and(|t| t.elapsed().as_secs() < 60);
        if !fresh {
            self.load_quotes().await;
        }
    }

    /// A price from the user's list, or else from the public search. Tells
    /// also whether it may be an old one.
    async fn look_up(&self, name: &str) -> Option<(Quote, bool)> {
        {
            let s = self.state.lock();
            if let Some(quote) = quotes::find(&s.quotes, name).filter(|q| q.contains_key("price")) {
                return Some((quote.clone(), !s.quote_error.is_empty()));
            }
        }
        let config = self.config();
        let symbol = quotes::public::search(self.market(&config), name).await.into_iter().next()?;
        let quote = quotes::public::fetch(self.market(&config), &[symbol]).await.into_iter().next()??;
        Some((quote, false))
    }

    pub(super) async fn tell_prices(&self, names: &[&str]) -> Result {
        self.fresh_quotes().await;
        let found = join_all(names.iter().map(|name| self.look_up(name))).await;
        let missing: Vec<&str> = names.iter().zip(&found).filter(|(_, f)| f.is_none()).map(|(name, _)| *name).collect();
        let rows: Vec<Value> = found.into_iter().flatten().map(|(quote, old)| quotes::for_model(&quote, old)).collect();
        if rows.is_empty() {
            let reason = format!("没有查到“{}”的行情，请核对名称，或者稍后再试", missing.join("”“"));
            return Err(Trouble::before(Fail::Service(reason)));
        }
        let mut answer = json!({"quotes": rows});
        if !missing.is_empty() {
            answer["not_found"] = json!(missing);
        }
        Ok(Outcome::Found(answer))
    }

    /// Prices of the last day, also of something the user has not listed.
    pub(super) async fn tell_history(&self, name: &str) -> Result {
        self.fresh_quotes().await;
        let Some((quote, old)) = self.look_up(name).await else {
            return Err(Trouble::before(Fail::Service(format!("没有查到“{name}”的行情，请核对名称，或者稍后再试"))));
        };
        let symbol = quotes::symbol(&quote).to_string();
        let listed = self.state.lock().quotes.iter().any(|q| quotes::symbol(q) == symbol);
        let history = if listed {
            self.load_history(&symbol).await;
            self.state.lock().histories.get(&symbol).cloned().unwrap_or_default()
        } else {
            quotes::public::history(self.market(&self.config()), Some(&quote), &symbol).await
        };
        Ok(Outcome::Found(json!({"now": quotes::for_model(&quote, old), "history": quotes::samples(&history)})))
    }

    // --------------------------------------------------------- data sources

    /// Which services can be asked for a kind of data, and which one is.
    pub(super) fn known_sources(&self, kind: &str) -> Res<Value> {
        let Some(kind) = Kind::parse(kind) else { return input("没有这类数据。") };
        let config = self.config();
        let now = kind.preferred(&config);
        let ready = self.sources.ready(kind);
        let used = ready.iter().find(|source| source.id == now).or(ready.first()).map(|source| source.name);
        let names: Vec<&str> = ready.iter().map(|source| source.name).collect();
        Ok(json!({"data": kind.name(), "used_now": used, "available": names,
            "note": "available 里的可以直接更换，其他来源需要先在控制页面填写密钥"}))
    }

    /// Ask another service from now on; `next` is any other one.
    pub(super) fn change_source(&self, kind: &str, name: &str) -> Res<String> {
        let Some(kind) = Kind::parse(kind) else { return input("没有这类数据。") };
        let ready = self.sources.ready(kind);
        let config = self.config();
        let now = kind.preferred(&config);
        let at = ready.iter().position(|source| source.id == now).unwrap_or(0);
        let wanted = name.to_lowercase();
        let named = |source: &&&'static Source| {
            source.id == wanted || source.name.to_lowercase().contains(&wanted) || wanted.contains(source.name)
        };
        let next = match name {
            "" => None,
            "next" if ready.len() > 1 => Some(ready[(at + 1) % ready.len()]),
            "next" => return input(format!("{}只有一个可用的来源，其他来源需要先填写密钥。", kind.name())),
            _ => ready.iter().find(named).copied(),
        };
        let Some(next) = next else {
            let names: Vec<&str> = ready.iter().map(|source| source.name).collect();
            return input(format!(
                "没有可用的来源“{name}”，现有：{}。其他来源需要先在控制页面填写密钥。",
                names.join("、")
            ));
        };
        let field = match kind {
            Kind::Weather => "weather_source",
            Kind::Shares => "share_source",
            Kind::Rates => "rate_source",
            Kind::Coins => "coin_source",
        };
        self.set_config(&json!({field: next.id}))?;
        // The screens show the new data at once.
        self.sources_changed();
        Ok(format!("{}的数据来源已改为{}。", kind.name(), next.name))
    }

    // -------------------------------------------------------------- memory

    /// Counts up whenever something is forgotten. An answer that is still being
    /// given then belongs to the time before.
    pub(super) fn memory_epoch(&self) -> u64 {
        self.state.lock().memory_epoch
    }

    /// Change the memory on the control page.
    pub async fn edit_memory(&self, operation: &str, fact: &str, replacement: &str) -> Res<()> {
        let _turn = self.memory_turn.lock().await;
        if operation != "add_fact" {
            self.state.lock().memory_epoch += 1;
        }
        match operation {
            "add_fact" => self.memory.keep_fact(fact, ""),
            "edit_fact" => self.memory.edit_fact(fact, replacement),
            "delete_fact" => self.memory.delete_fact(fact),
            "clear_turns" => {
                self.forget_talk();
                self.calls.clear(Some("memory"));
                self.memory.clear_turns()
            }
            "clear_facts" => {
                self.calls.clear(Some("memory"));
                self.memory.clear_facts()
            }
            _ => input("请检查记忆操作或内容。"),
        }
    }

    /// Remember something, instead of something else if `replaces` names it.
    pub(super) async fn save_fact(&self, text: &str, replaces: &str) -> Result {
        let _turn = self.memory_turn.lock().await;
        let config = self.config();
        if !config.memory_enabled {
            return not_done("记忆功能没有启用，可以在控制页面的“记忆”中启用。");
        }
        // What is replaced is gone. Nobody may get around a tool that is
        // switched off that way.
        if !replaces.is_empty() && config.permission("memory_delete") == Permission::Off {
            return not_done("“删除记忆”已经停用，所以旧内容不能被取代，只能另外添加新内容");
        }
        let old = self.memory.all()?.facts.into_iter().find(|fact| fact_id(fact) == replaces);
        self.memory.keep_fact(text, replaces)?;
        // Whoever was misunderstood can have it back.
        let old = old.map(|old| format!("原来记的是“{old}”。")).unwrap_or_default();
        Ok(Outcome::Done(format!("好的，记住了。{old}")))
    }

    pub(super) async fn forget_fact(&self, id: &str) -> Result {
        let _turn = self.memory_turn.lock().await;
        let facts = self.memory.all()?.facts;
        let Some(fact) = facts.iter().find(|fact| fact_id(fact) == id) else {
            return not_done("没有这个编号。");
        };
        self.memory.delete_fact(fact)?;
        Ok(Outcome::Done(format!("已删除这条记忆：{fact}。")))
    }

    /// What was said at a time or about something.
    pub(super) fn find_memory(&self, words: &str, from: &str, to: &str) -> Result {
        let now = crate::localtime::now();
        let day = |text: &str| -> std::result::Result<Option<Date>, Trouble> {
            match text {
                "" => Ok(None),
                text => text.parse().map(Some).or_else(|_| not_done(format!("日期格式不对：{text}，应为 2026-12-20"))),
            }
        };
        let (from, to) = (day(from)?, day(to)?);
        let span = (from.is_some() || to.is_some()).then(|| {
            let first = from.unwrap_or(Date::MIN);
            let last = to.or(from).unwrap_or(Date::MAX);
            recall::Span::between(first, last.saturating_add(1.day()), now.time_zone())
        });
        if words.is_empty() && span.is_none() {
            return not_done("请填写要找的内容，或者日期。");
        }
        let all = self.memory.all()?;
        let (found, elsewhere) = recall::look(&all, words, span, 8);
        if found.facts.is_empty() && found.turns.is_empty() {
            return not_done("没有找到相关的记录。");
        }
        let turn = |t: &Turn| json!({"time": recall::moment(t.at, &now), "user": t.transcript, "assistant": t.reply});
        let mut value = json!({"facts": found.facts.iter().map(|f| json!({"id": fact_id(f), "text": f})).collect::<Vec<_>>(),
            "conversations": found.turns.iter().map(turn).collect::<Vec<_>>()});
        if elsewhere {
            value["note"] = json!("那段时间里没有找到，这些是其他时间的。");
        }
        Ok(Outcome::Found(value))
    }

    // --------------------------------------------------- for every question

    /// What a model has to know about the things of this user. It is the same
    /// for a long time.
    pub(super) fn about(&self, config: &Config, off: &[Tool]) -> String {
        let model = config.model(Role::Chat);
        let mut about = format!("资料\n- 当前对话模型：{model}。用户所在的城市是{}。", config.cities[0]);
        let mut add = |title: &str, names: Vec<&str>| {
            if !names.is_empty() {
                about.push_str(&format!("{title}：{}。", names[..names.len().min(NAMES)].join("、")));
            }
        };
        add("屏幕上的城市", config.cities.iter().map(String::as_str).collect());
        add("屏幕上的行情（自选）", config.quotes.iter().map(|q| q.name.as_str()).collect());
        add("收藏的电台", config.stations.iter().map(|s| s.name.as_str()).collect());
        let apps = self.apps.list();
        add(
            "安装的应用",
            apps.iter().filter(|app| config.is_on(app.id)).map(|app| app.manifest.name.as_str()).collect(),
        );
        // Whoever tries the others only makes the user wait.
        let sources = self.sources("auto").unwrap_or_default();
        let ready = sources.iter().filter(|source| self.expect_login(source).is_ok());
        add("可以点歌的来源", ready.filter_map(|source| Shelf::of(source)).map(Shelf::name).collect());
        let closed =
            |provider: &Provider| self.sources(provider.key()).is_ok() && self.expect_login(provider.key()).is_err();
        add("没有登录的音乐平台", Provider::WEB.into_iter().filter(closed).map(Provider::short).collect());
        if !config.memory_enabled {
            about.push_str("记忆功能没有启用，不能记住事情，用户可以在控制页面的“记忆”中启用。");
        }
        // Otherwise a model looks for a way around, or says there is no such
        // thing.
        if !off.is_empty() {
            let names: Vec<&str> = off.iter().take(NAMES).map(|tool| tool.title.as_str()).collect();
            let names = names.join("、");
            about.push_str(&format!(
                "用户停用了这些功能：{names}。用户要用到时，直接说明已经停用，可以在控制页面的“工具”中打开，不要用别的办法代替。"
            ));
        }
        about
    }

    /// The moment at which a question is asked. This is a glance at what the
    /// screens show anyway, so that a model need not ask for it.
    pub(super) fn moment(&self, config: &Config) -> String {
        let volume = self.state.lock().loudness;
        let volume = match volume {
            Some(volume) if volume.muted => "已静音。".to_string(),
            Some(volume) => format!("音量 {}%。", volume.percent),
            None => String::new(),
        };
        let place = match (config.has_note(), config.music_screen.is_empty()) {
            (false, _) => "",
            (true, true) => "由电脑播放。",
            (true, false) => "由 NOTE4 播放。",
        };
        let music = music_state(&self.player.snapshot());
        format!("（{}。音乐：{music}。{place}{volume}屏幕显示：{}。）", prompts::now(), self.shown_page())
    }
}

/// How far away a day is, by its date or by its name.
pub(super) fn tell_date(date: &str, festival: &str, lunar: &str) -> Result {
    let today = crate::localtime::now().date();
    let day = match (date, festival, lunar) {
        ("", "", "") => Some(today),
        ("", "", lunar) => dates::lunar_day(lunar, today),
        ("", festival, _) => dates::festival(festival, today),
        (date, ..) => date.parse().ok(),
    };
    let Some(day) = day else { return not_done("没有这一天，请检查日期。") };
    let mut answer =
        json!({"date": day.to_string(), "weekday": weekday(day), "days_from_today": dates::days_until(today, day)});
    if !festival.is_empty() {
        answer["festival"] = json!(festival);
    }
    if let Some(name) = dates::lunar_name(day) {
        answer["lunar"] = json!(name);
    }
    Ok(Outcome::Found(answer))
}
