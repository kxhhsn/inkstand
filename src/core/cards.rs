//! The cards of the start page: what they show, and what is behind them.

use std::time::Duration;

use serde_json::{Map, Value, json};

use super::pages::{Page, start_of};
use super::{Ask, Core, State};
use crate::apps::Apps;
use crate::config::{Board, Tile};
use crate::music::player::Snapshot;
use crate::queries::{Queries, Query};
use crate::remote::profiles::{TOOL, app};
use crate::render::home::{self, PLACES, home_cards};
use crate::render::scene::{self, Card, Month, SIGN};
use crate::render::{Panel, note};
use crate::util::Res;
use crate::{quotes, weather};

/// How old a value of an own interface may get while somebody can see it.
const FACTS_EVERY: Duration = Duration::from_secs(300);
/// One that could not be read is tried again sooner.
const FACTS_AGAIN: Duration = Duration::from_secs(60);

/// What one of the user's own interfaces said last.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Fact {
    value: String,
    /// The time of day it was read.
    at: String,
    failed: bool,
}

/// What a card does when it is chosen.
pub(super) enum Behind {
    Page(Page),
    /// Asks one of the user's own interfaces and tells the answer.
    Interface(String),
}

fn interface(tile: &Tile) -> Option<&str> {
    tile.kind.strip_prefix(TOOL)
}

/// What the cards are made of, beside the state.
#[derive(Clone, Copy)]
pub(super) struct Things<'a> {
    pub queries: &'a Queries,
    pub apps: &'a Apps,
    pub music: &'a Snapshot,
    pub songs: usize,
    pub panel: Panel,
}

fn name(tile: &Tile, things: Things) -> String {
    match (interface(tile), app(&tile.kind)) {
        (Some(id), _) => things.queries.find(id).map_or_else(|| "接口".into(), |q| q.name),
        (_, Some(id)) => things.apps.name(id).unwrap_or_else(|| "应用".into()),
        _ => crate::config::tile_name(&tile.kind).into(),
    }
}

/// How large the pictures are that applications draw for the cards of a page,
/// where those have room for one.
pub(super) fn card_sizes(page: Page, panel: Panel, count: usize) -> Vec<Option<(u16, u16)>> {
    let start = page == Page::Home;
    match panel {
        Panel::Wide => {
            let cards = if start { home_cards(count) } else { home::more_cards(count) };
            cards.into_iter().map(|card| Some(home::inside(card))).collect()
        }
        Panel::Note if start => note::home_cards(count).into_iter().map(|card| Some(note::inside(card))).collect(),
        // One below the other.
        Panel::Note => vec![None; count],
    }
}

/// The cards of a start page: those that stand on it, and those that have no
/// room there.
pub(super) struct Deck {
    pub here: Vec<Tile>,
    pub rest: Vec<Tile>,
}

impl Deck {
    /// How many can be chosen on the start page.
    pub(super) fn places(&self) -> usize {
        self.here.len() + usize::from(!self.rest.is_empty())
    }

    /// The cards of the start page, or of the page with the others.
    pub(super) fn on(&self, page: Page) -> &[Tile] {
        if page == Page::More { &self.rest } else { &self.here }
    }

    /// How many can be chosen on one of these pages.
    pub(super) fn count(&self, page: Page) -> usize {
        if page == Page::More { self.rest.len() } else { self.places() }
    }

    /// What is behind a card.
    pub(super) fn behind(&self, page: Page, index: usize) -> Behind {
        if page == Page::Home && index == SIGN {
            return Behind::Page(Page::Apps);
        }
        match self.on(page).get(index) {
            Some(tile) => match interface(tile) {
                Some(id) => Behind::Interface(id.to_string()),
                None => Behind::Page(Page::named(&tile.kind)),
            },
            None if page == Page::Home && !self.rest.is_empty() => Behind::Page(Page::More),
            None => Behind::Page(Page::Home),
        }
    }
}

impl State {
    /// The cards of a view. Each kind of screens has its own, and an
    /// application only stands where it can be opened.
    pub(super) fn deck(&self, view: &str, apps: &Apps) -> Deck {
        let panel = self.panel_of(view);
        let fits = |tile: &&Tile| {
            let app = app(&tile.kind).and_then(|id| apps.find(id));
            app.is_none_or(|app| app.manifest.fits(panel))
        };
        let mut here: Vec<Tile> = self.config.boards[&panel].home.iter().filter(fits).cloned().collect();
        if here.is_empty() {
            here.push(Tile { kind: "apps".into() });
        }
        let rest = if here.len() > PLACES { here.split_off(PLACES - 1) } else { Vec::new() };
        Deck { here, rest }
    }

    /// Interfaces whose values can be seen on these views now, or on the start
    /// pages that somebody arranges, and how old those may be.
    pub(super) fn wanted_facts(&self, shown: &[String], starts: &[String], apps: &Apps) -> Vec<(Ask, Duration)> {
        let mut want = Vec::new();
        let seen = shown.iter().filter(|view| matches!(self.seen(view).page, Page::Home | Page::More));
        for view in seen.chain(starts) {
            let Deck { here, rest } = self.deck(view, apps);
            for id in here.iter().chain(&rest).filter_map(interface) {
                let failed = self.facts.get(id).is_some_and(|fact| fact.failed);
                let ask = Ask::Fact(id.to_string());
                if !want.iter().any(|(known, _)| *known == ask) {
                    want.push((ask, if failed { FACTS_AGAIN } else { FACTS_EVERY }));
                }
            }
        }
        want
    }

    /// The kinds of screens, for the control page: what it has to know of them,
    /// and where the cards are on the picture of their start page, so that the
    /// user can take hold of them.
    pub(super) fn panels_state(&self, apps: &Apps) -> Value {
        let row = |panel: Panel| {
            let cards = panel.home_cards(self.deck(&start_of(panel), apps).places());
            json!({"id": panel, "name": panel.name(), "also": panel.also(), "size": panel.size(),
                "touch": panel.touch(), "enlarges": panel.enlarges(), "places": cards.iter().map(|r| [r.x0, r.y0, r.x1, r.y1]).collect::<Vec<_>>()})
        };
        Panel::ALL.into_iter().map(row).collect()
    }

    /// The values as the control page shows them.
    pub(super) fn facts_state(&self) -> Value {
        let fact = |(id, fact): (&String, &Fact)| {
            (id.clone(), json!({"value": fact.value, "at": fact.at, "failed": fact.failed}))
        };
        Value::Object(self.facts.iter().map(fact).collect())
    }

    /// `size` is that of a picture on the card.
    fn card(&self, tile: &Tile, things: Things, size: Option<(u16, u16)>) -> Card {
        if let Some(card) = super::apps::card(things.apps, &tile.kind, things.panel, size) {
            return card;
        }
        match tile.kind.as_str() {
            "weather" => Card::Weather(weather::scene(&self.config.cities, 0, &self.weathers)),
            "assets" => Card::Assets(self.quotes.iter().take(6).map(quotes::row).collect()),
            "music" => music_card(things.music, things.songs),
            "calendar" => Card::Calendar(Month::away(0)),
            _ => {
                let fact = interface(tile).and_then(|id| self.facts.get(id)).cloned().unwrap_or_default();
                let at = match fact.at.as_str() {
                    "" if fact.failed => "连接不上".to_string(),
                    "" => "正在读取".to_string(),
                    at if fact.failed => format!("上次更新 {at}"),
                    at => format!("{at} 更新"),
                };
                let value = if fact.value.is_empty() { "--".into() } else { fact.value };
                Card::Fact { name: name(tile, things), value, at }
            }
        }
    }

    pub(super) fn home_scene(&self, deck: &Deck, focus: Option<usize>, things: Things) -> scene::Home {
        let sizes = card_sizes(Page::Home, things.panel, deck.places());
        let shown = deck.here.iter().zip(sizes);
        let mut cards: Vec<Card> = shown.map(|(tile, size)| self.card(tile, things, size)).collect();
        if !deck.rest.is_empty() {
            cards.push(Card::More(deck.rest.iter().map(|tile| name(tile, things)).collect()));
        }
        scene::Home { focus: focus.map(|i| if i == SIGN { i } else { i.min(cards.len() - 1) }), cards }
    }

    pub(super) fn more_scene(&self, deck: &Deck, focus: Option<usize>, things: Things) -> scene::Home {
        let sizes = card_sizes(Page::More, things.panel, deck.rest.len());
        let shown = deck.rest.iter().zip(sizes);
        let cards: Vec<Card> = shown.map(|(tile, size)| self.card(tile, things, size)).collect();
        scene::Home { focus: focus.map(|i| i.min(cards.len().saturating_sub(1))), cards }
    }
}

impl Core {
    pub(super) async fn load_fact(&self, id: &str) {
        let Some(query) = self.queries.find(id).filter(Query::is_card) else {
            self.state.lock().facts.remove(id);
            return;
        };
        let data = query.fetch(&self.http, "", &Map::new()).await;
        let value = data.ok().and_then(|data| query.short(&data));
        let now = crate::localtime::now();
        let mut s = self.state.lock();
        let fact = s.facts.entry(id.to_string()).or_default();
        fact.failed = value.is_none();
        if let Some(value) = value {
            (fact.value, fact.at) = (value, format!("{:02}:{:02}", now.hour(), now.minute()));
        }
    }

    /// An interface was changed or deleted, so what it said before counts no
    /// longer. One that nobody may ask again and again leaves the start page.
    pub fn interface_changed(&self, id: &str) -> Res<()> {
        let mut s = self.state.lock();
        s.facts.remove(id);
        s.asked.remove(&Ask::Fact(id.to_string()));
        drop(s);
        self.wake.notify_one();
        self.touch();
        let kind = format!("{TOOL}{id}");
        let config = self.config();
        let fits = self.queries.find(id).is_some_and(|query| query.is_card());
        let stands = |board: &&mut Board| board.home.iter().any(|tile| tile.kind == kind);
        let mut boards = config.boards.clone();
        if fits || !boards.values_mut().any(|board| stands(&board)) {
            return Ok(());
        }
        for Board { home, .. } in boards.values_mut() {
            home.retain(|tile| tile.kind != kind);
            if home.is_empty() {
                home.push(Tile { kind: "weather".into() });
            }
        }
        self.set_config(&json!({"boards": boards})).map(drop)
    }
}

fn music_card(music: &Snapshot, songs: usize) -> Card {
    let cover = scene::Cover(None);
    if music.title.is_empty() {
        let artist = if songs > 0 { format!("本地 {songs} 首") } else { String::new() };
        return Card::Music { title: "未播放".into(), artist, status: String::new(), playing: false, cover };
    }
    Card::Music {
        title: music.title.clone(),
        artist: music.artist.clone(),
        status: if music.playing { "正在播放" } else { "已暂停" }.into(),
        playing: music.playing,
        cover,
    }
}
