//! Finding and choosing songs from every source the user enabled.

use std::sync::Arc;
use std::time::{Duration, Instant};

use log::warn;
use serde_json::{Value, json};

use super::pages::Page;
use super::shelves::{self, NO_DESKTOP, Shelf, Songs};
use super::{COVER_DELAY, Core};
use crate::covers;
use crate::music::library::{self, LocalTrack, music_name};
use crate::music::online::{OnlineTrack, Provider, RESULT_LIMIT};
use crate::music::player::{MusicAction, Snapshot, cover_path};
use crate::music::radio;
use crate::render::scene;
use crate::util::{Fail, Res, chars, input, platform};

#[derive(Clone, Debug, PartialEq)]
pub enum Found {
    Local(LocalTrack),
    Online(OnlineTrack),
}

impl Found {
    pub fn id(&self) -> String {
        match self {
            Self::Local(t) => t.id.clone(),
            Self::Online(t) => t.id(),
        }
    }

    /// The two lines of a list. `labelled` tells where the song is from.
    pub fn row(&self, labelled: bool) -> (String, String) {
        let (title, artist) = self.names();
        let (label, album) = match self {
            Self::Local(_) => ("本地", ""),
            Self::Online(t) => (t.provider.short(), t.album.as_str()),
        };
        let parts = [artist, if labelled { label } else { "" }, album];
        let parts: Vec<&str> = parts.into_iter().filter(|part| !part.is_empty()).collect();
        (title.to_string(), parts.join(" · "))
    }

    /// Whether it is too short to be the whole song.
    pub(super) fn is_piece(&self) -> bool {
        matches!(self, Self::Online(t) if (1..100).contains(&t.length))
    }

    pub(super) fn names(&self) -> (&str, &str) {
        match self {
            Self::Local(t) => (&t.title, &t.artist),
            Self::Online(t) => (&t.title, &t.artist),
        }
    }

    pub fn public(&self) -> Value {
        let (title, artist) = self.names();
        let (source, label, album, seconds, members) = match self {
            Self::Local(t) => ("local", "本地", t.album.as_str(), t.seconds, false),
            Self::Online(t) => (t.provider.key(), t.provider.label(), t.album.as_str(), t.length, t.members),
        };
        json!({"id": self.id(), "title": title, "artist": artist, "source": source, "source_label": label,
               "album": album, "seconds": seconds, "members": members})
    }
}

/// How well a track answers a request: 3 names title and artist, 2 the exact
/// title, 1 only contains the words.
fn score(query: &str, track: &Found) -> u8 {
    let (title, artist) = track.names();
    // Services put remarks behind the title, most of all behind that of the
    // version everybody knows.
    let title = if matches!(track, Found::Online(_)) { library::bare(title) } else { title };
    let (title, artist) = (music_name(title), music_name(artist));
    if query == title {
        return 2;
    }
    let both = [
        format!("{artist}{title}"),
        format!("{title}{artist}"),
        format!("{artist}的{title}"),
        format!("{title}的{artist}"),
    ];
    if !artist.is_empty() && both.iter().any(|b| b == query) {
        return 3;
    }
    (!query.is_empty() && title.contains(query)) as u8
}

/// Best matches first. Otherwise the order of the source counts, but nobody
/// wants to hear a mere piece of a song.
pub fn rank(query: &str, mut tracks: Vec<Found>) -> Vec<Found> {
    let query = music_name(query);
    tracks.sort_by_cached_key(|t| (std::cmp::Reverse(score(&query, t)), t.is_piece()));
    tracks
}

/// Aborts a search when the request that waits for it is given up.
struct Abandon(tokio::task::AbortHandle);

impl Drop for Abandon {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl Core {
    /// Sources to search: the one the user switched to, then the others in the
    /// order of the settings.
    pub(super) fn sources(&self, source: &str) -> Res<Vec<String>> {
        let s = self.state.lock();
        let usable = |name: &&str| !(s.app.server && Shelf::of(name).is_some_and(Shelf::is_web));
        let enabled = s.config.music_sources.iter().map(String::as_str).filter(usable);
        let sources: Vec<&str> = match source {
            "auto" => s.source.into_iter().chain(enabled.filter(|name| Some(*name) != s.source)).collect(),
            "online" => enabled.filter(|name| *name != "local").collect(),
            _ if Shelf::of(source).is_some() && !usable(&source) => return platform(NO_DESKTOP),
            _ if Shelf::of(source).is_some() => vec![source],
            _ => return input("没有这个音源。"),
        };
        Ok(sources.into_iter().map(String::from).collect())
    }

    /// Look for songs and show them, for the control page. Says how many were
    /// found, or why there are none.
    pub async fn find_music(&self, query: &str, source: &str) -> Res<String> {
        let query = query.trim();
        if chars(query) > 120 || (query.is_empty() && source != "radio") {
            return input("请输入歌名或歌手，最多 120 字。");
        }
        let sources = self.sources(source)?;
        let Some(me) = self.me.upgrade() else { return platform("搜索已取消。") };
        self.cancel_search();
        let query = query.to_string();
        let task = tokio::spawn(async move { me.search_sources(&query, &sources).await });
        let id = {
            let mut s = self.state.lock();
            s.search_message = "正在搜索歌曲…".into();
            s.searches += 1;
            s.search = Some((s.searches, task.abort_handle()));
            s.searches
        };
        self.touch();
        let _abandon = Abandon(task.abort_handle());
        let result = task.await.unwrap_or_else(|_| platform("搜索已取消。"));
        {
            let mut s = self.state.lock();
            if s.search.as_ref().is_some_and(|(current, _)| *current == id) {
                s.search = None;
            }
        }
        self.touch();
        result
    }

    pub fn cancel_search(&self) {
        if let Some((_, task)) = self.state.lock().search.take() {
            task.abort();
        }
    }

    async fn search_sources(&self, query: &str, sources: &[String]) -> Res<String> {
        let mut errors: Vec<String> = Vec::new();
        for source in sources {
            match self.look_in(source, query).await {
                Ok(songs) if songs.is_empty() => {}
                Ok(songs) => {
                    let view = self.state.lock().here();
                    let count = songs.len();
                    self.show_results(songs, Some(&view));
                    return Ok(format!("找到 {count} 首，请选择歌曲。"));
                }
                Err(Fail::Platform(text)) if errors.contains(&text) => {}
                Err(Fail::Platform(text)) => errors.push(text),
                Err(e) => return Err(e),
            }
        }
        let message = match () {
            _ if !errors.is_empty() => errors.join(" "),
            _ if query.is_empty() => "还没有收藏电台，可以在控制页的“音乐 - 网络电台”中添加。".into(),
            _ => format!("没有找到“{query}”。"),
        };
        let mut s = self.state.lock();
        (s.found, s.search_message) = (Arc::default(), message.clone());
        Ok(message)
    }

    /// Play a song from the library or the own server instead of the piece of
    /// it that a service has just begun.
    pub(super) async fn whole_song(&self, query: &str, sources: &[String], view: &str) -> Option<String> {
        if !self.player.snapshot().trial {
            return None;
        }
        for source in sources.iter().filter(|source| matches!(source.as_str(), "local" | "server")) {
            let wanted = music_name(query);
            let songs = self.look_in(source, query).await.unwrap_or_default();
            if let Some(song) = songs.into_iter().find(|t| score(&wanted, t) >= 2)
                && let Ok(reply) = self.play_found(&[song], 0, view).await
            {
                self.started(Shelf::of(source)?, view);
                return Some(reply);
            }
        }
        None
    }

    /// What a source finds, the best match first.
    pub(super) async fn look_in(&self, source: &str, query: &str) -> Res<Vec<Found>> {
        let songs = match Provider::parse(source) {
            Some(provider) => self.search_provider(provider, query).await?,
            None => self.player.find_local(query).await.into_iter().map(Found::Local).collect(),
        };
        let mut songs = rank(query, songs);
        songs.truncate(RESULT_LIMIT);
        Ok(songs)
    }

    pub(super) async fn search_provider(&self, provider: Provider, query: &str) -> Res<Vec<Found>> {
        let found = match provider {
            Provider::Radio => {
                let config = self.config();
                let named = radio::saved(&config.stations, query);
                let named = |t: &OnlineTrack| named.iter().any(|s| s.url == t.locator);
                shelves::saved_stations(&config).into_iter().filter(named).collect()
            }
            Provider::Server => {
                let server = &self.player.server;
                server.search(&self.http, &self.player.server_config(), query).await?
            }
            _ => self.player.web.search(provider, query).await?,
        };
        Ok(found.into_iter().map(Found::Online).collect())
    }

    /// Put songs into the list, and open that on a view.
    fn show_results(&self, tracks: Vec<Found>, view: Option<&str>) {
        {
            let mut s = self.state.lock();
            s.search_message = format!("共 {} 首", tracks.len());
            s.found = Arc::new(tracks);
            s.shelf = Some(Shelf::Found);
            s.list_message.clear();
            for v in s.views.values_mut() {
                v.song = 0;
            }
            if let Some(view) = view {
                let v = s.view(view);
                v.open(Page::MusicList);
                v.used = Instant::now();
            }
        }
        self.touch();
    }

    /// Lists a user can look through on the control page.
    pub async fn browse_music(&self, list: &str, id: &str) -> Res<Value> {
        let server = &self.player.server;
        let config = self.player.server_config();
        let tracks = match list {
            "playlists" => {
                let lists = server.playlists(&self.http, &config).await?;
                let row = |(name, id): &(String, String)| json!({"name": name, "id": id});
                return Ok(json!({"playlists": lists.iter().map(row).collect::<Vec<_>>()}));
            }
            "playlist" => server.playlist(&self.http, &config, id).await?,
            "random" => server.random(&self.http, &config).await?,
            _ => return input("没有这个歌单。"),
        };
        if tracks.is_empty() {
            return platform("这个歌单是空的。");
        }
        self.show_results(tracks.into_iter().map(Found::Online).collect(), None);
        Ok(json!({"message": "已列出歌单里的歌曲。"}))
    }

    /// Go on with what is there, or pick something.
    pub(super) async fn play_anything(&self, source: &str, view: &str) -> Res<String> {
        // Somebody who has just switched to a source wants to hear that.
        if source == "auto" && !self.state.lock().switched {
            if !self.player.is_idle() {
                return self.player.order(MusicAction::Resume).await;
            }
            if let Some(Ok(reply)) = self.player.play_again().await {
                self.state.lock().song_started(view);
                return Ok(reply);
            }
        }
        self.surprise(source, view).await
    }

    /// A song of this shelf plays now. Show it, and open the list there.
    pub(super) fn started(&self, shelf: Shelf, view: &str) {
        {
            let mut s = self.state.lock();
            (s.shelf, s.switched) = (Some(shelf), false);
            s.list_message.clear();
            s.song_started(view);
        }
        self.settle_cover(true);
        self.touch();
    }

    pub(super) async fn play_found(&self, list: &[Found], index: usize, view: &str) -> Res<String> {
        let reply = match &list[index] {
            Found::Online(track) => {
                // The queue continues with the other results of this source.
                let queue: Vec<OnlineTrack> = list
                    .iter()
                    .filter_map(|f| match f {
                        Found::Online(t) if t.provider == track.provider => Some(t.clone()),
                        _ => None,
                    })
                    .collect();
                let position = queue.iter().position(|t| t == track).unwrap_or(0);
                self.player.play_online(queue, position).await?
            }
            Found::Local(track) => {
                let queue = |f: &Found| if let Found::Local(t) = f { Some(t.clone()) } else { None };
                let queue: Vec<LocalTrack> = list.iter().filter_map(queue).collect();
                let position = queue.iter().position(|t| t.id == track.id).unwrap_or(0);
                // After a single song the library goes on.
                if queue.len() > 1 {
                    self.player.play_local(queue, position).await?
                } else {
                    self.player.play_file(&track.id).await?
                }
            }
        };
        {
            let mut s = self.state.lock();
            s.switched = false;
            s.song_started(view);
        }
        self.settle_cover(true);
        self.touch();
        Ok(reply)
    }

    /// Start a station from the directory or from the saved ones.
    pub async fn play_station(&self, name: &str, url: &str) -> Res<String> {
        let url = crate::urls::stream(url)?;
        let list: Vec<Found> = shelves::saved_stations(&self.config()).into_iter().map(Found::Online).collect();
        let wanted = Found::Online(OnlineTrack::new(Provider::Radio, name, "", &url));
        let view = self.state.lock().here();
        let reply = match list.iter().position(|f| f.id() == wanted.id()) {
            Some(index) => self.play_found(&list, index, &view).await?,
            None => self.play_found(&[wanted], 0, &view).await?,
        };
        self.started(Shelf::Online(Provider::Radio), &view);
        Ok(reply)
    }

    /// Play a song of any list, and go on with the others of the same list.
    /// Without a view the main screen shows it.
    pub async fn select_track(&self, id: &str, from: Option<Shelf>, view: Option<&str>) -> Res<String> {
        let view = view.map_or_else(|| self.state.lock().led(), String::from);
        let Some((shelf, songs, index)) = self.shelf_with(id, from) else {
            return input("歌曲已不在当前结果中，请重新搜索。");
        };
        if matches!(songs, Songs::Library(_)) {
            let reply = self.player.play_file(id).await?;
            self.started(shelf, &view);
            return Ok(reply);
        }
        let list = songs.all();
        let online = matches!(list[index], Found::Online(_));
        if online {
            let mut s = self.state.lock();
            s.search_message = "正在打开播放器…".into();
            s.list_message = format!("正在打开“{}”…", list[index].names().0);
            drop(s);
            self.touch();
        }
        let result = self.play_found(&list, index, &view).await;
        {
            let mut s = self.state.lock();
            if shelf == Shelf::Found || online {
                s.search_message = result.as_ref().map_or_else(|e| e.to_string(), String::clone);
            }
            s.list_message = result.as_ref().err().map(|e| e.to_string()).unwrap_or_default();
            if result.is_ok() {
                s.shelf = Some(shelf);
            }
        }
        self.touch();
        result
    }

    /// Songs of the library that fit some words, for the control page.
    pub fn library_page(&self, words: &str, from: usize) -> Value {
        let all;
        let found;
        let tracks: &[LocalTrack] = if words.trim().is_empty() {
            all = self.player.library.tracks();
            &all
        } else {
            found = self.player.library.find(words);
            &found
        };
        let rows: Vec<Value> = tracks.iter().skip(from).take(100).map(|t| Found::Local(t.clone()).public()).collect();
        json!({"total": tracks.len(), "from": from, "tracks": rows})
    }

    pub(super) async fn toggle_music(&self, view: &str) -> Res<()> {
        let music = self.player.snapshot();
        if music.interaction_paused && !self.player.is_idle() {
            // During a conversation “pause” means: do not continue afterwards.
            self.player.command(MusicAction::Pause).await;
        } else if self.player.is_idle() {
            let result = self.play_anything("auto", view).await;
            self.state.lock().search_message = result.unwrap_or_else(|e| e.to_string());
        } else {
            let action = if music.paused { MusicAction::Resume } else { MusicAction::Pause };
            self.player.command(action).await;
        }
        Ok(())
    }

    // -------------------------------------------------------- song list

    pub(super) fn rescan(&self) {
        self.spawn(|me| async move {
            if me.player.rescan(Duration::from_secs(5)).await {
                me.touch();
            }
        });
    }

    pub(super) async fn play_selected(&self, view: &str) -> Res<()> {
        let library = self.player.library.tracks();
        let (shelf, song) = {
            let s = &mut *self.state.lock();
            let index = s.view(view).song;
            let shelf = s.shelf(&library);
            (shelf, s.songs(shelf, &library).get(index))
        };
        let Some(song) = song else { return Ok(()) };
        match self.select_track(&song.id(), Some(shelf), Some(view)).await {
            Ok(_) => self.state.lock().song_started(view),
            // The reason is shown beside the list.
            Err(e) => {
                warn!("播放失败：{e}");
                self.state.lock().list_message = e.to_string();
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------ covers

    /// Picture of the song that is playing.
    pub(super) fn playing_cover(&self, music: &Snapshot) -> Option<covers::Source> {
        match (&music.path, &music.track_id) {
            (Some(path), _) => Some(covers::Source::Track(path.clone())),
            (None, Some(id)) => {
                Some(cover_path(&self.cover_files, id)).filter(|p| p.is_file()).map(covers::Source::Picture)
            }
            _ => None,
        }
    }

    /// The cover of the current song as it was stored.
    pub async fn cover_file(&self) -> Option<Vec<u8>> {
        let source = self.playing_cover(&self.player.snapshot())?;
        tokio::task::spawn_blocking(move || covers::original(&source)).await.ok()?
    }

    /// The player changed; the lyrics follow at once, the cover a bit later.
    pub(super) fn music_changed(&self) {
        self.settle_cover(false);
        self.touch();
        self.wake.notify_one();
    }

    /// Give every view the picture of the current song: at once if nobody is
    /// looking at the old one, otherwise after a short rest.
    pub(super) fn settle_cover(&self, now: bool) {
        let cover = self.playing_cover(&self.player.snapshot());
        let mut wake = false;
        for v in self.state.lock().views.values_mut() {
            if cover == v.now_cover {
                v.now_cover_due = None;
            } else if now || !matches!(v.page, Page::Music | Page::Home) || v.now_cover.is_none() || cover.is_none() {
                v.now_cover = cover.clone();
                v.now_cover_due = None;
            } else if v.now_cover_due.is_none() {
                v.now_cover_due = Some(Instant::now() + COVER_DELAY);
                wake = true;
            }
        }
        if wake {
            self.wake.notify_one();
        }
    }
}

/// What plays, in the words a model gets to read.
pub(super) fn music_state(m: &Snapshot) -> String {
    if m.title.is_empty() {
        return "没有播放".into();
    }
    let how = if m.paused { "已暂停" } else { "正在播放" };
    let singer = if m.artist.is_empty() { String::new() } else { format!("{}的", m.artist) };
    let place = if m.count > 1 { format!("，列表第 {} 首，共 {} 首", m.place, m.count) } else { String::new() };
    format!("{how}{singer}《{}》，{}{place}", m.title, m.source_label.unwrap_or("本地"))
}

/// A song in one line.
pub fn spoken_name(m: &Snapshot) -> String {
    if m.artist.is_empty() { m.title.clone() } else { format!("{} · {}", m.title, m.artist) }
}

/// The playback page while nothing plays: what its button would do.
pub fn idle_scene(m: &Snapshot, shelf: Shelf, songs: usize, three_keys: bool) -> scene::Music {
    let hint = |text: &str| (text.to_string(), false);
    let hints = if three_keys {
        [hint("按确认键开始播放"), hint("或按住确认键说“放一首……”")]
    } else {
        [hint("按播放键开始"), hint("或者说“放一首……”")]
    };
    scene::Music {
        status: "没有在播放".into(),
        title: "随便听听".into(),
        artist: if shelf == Shelf::Local { format!("本地 {songs} 首") } else { shelf.name().into() },
        lines: hints.to_vec(),
        error: m.error.clone(),
        playing: false,
        cover: scene::Cover(None),
    }
}

/// The playback page.
pub fn playing_scene(m: &Snapshot) -> scene::Music {
    let mut status = if m.playing && m.trial {
        "试听片段"
    } else if m.playing {
        "正在播放"
    } else if m.paused {
        "已暂停"
    } else {
        "未播放"
    }
    .to_string();
    if let Some(label) = m.source_label {
        status.push_str(&format!(" · {label}"));
    }
    let station = m.source == Some(Provider::Radio.key());
    let nothing = if station { "正在直播" } else { "暂无歌词" };
    let lines = if m.lines.is_empty() && !m.title.is_empty() { vec![(nothing.into(), false)] } else { m.lines.clone() };
    scene::Music {
        status,
        title: m.title.clone(),
        // A station tells the song it plays, but not every one does.
        artist: if station && m.artist.is_empty() { "网络电台".into() } else { m.artist.clone() },
        lines,
        error: m.error.clone(),
        playing: m.playing,
        cover: scene::Cover(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn online(title: &str, artist: &str) -> Found {
        Found::Online(OnlineTrack::new(Provider::Server, title, artist, &format!("{artist}/{title}")))
    }

    #[test]
    fn exact_titles_win() {
        let list = vec![online("晴天娃娃", "x"), online("晴天", "翻唱"), online("晴天", "周杰伦")];
        for query in ["周杰伦的晴天", "周杰伦 晴天"] {
            assert_eq!(rank(query, list.clone())[0].names(), ("晴天", "周杰伦"));
        }
        assert_eq!(rank("晴天", list)[0].names().1, "翻唱", "the order of the source");
        // What a service really answered.
        let timed = |title: &str, artist: &str, length: u32| {
            let track = OnlineTrack::new(Provider::Qq, title, artist, &format!("{artist}/{title}"));
            Found::Online(OnlineTrack { length, ..track })
        };
        let list = vec![
            timed("因为爱情", "沈腾", 78),
            timed("因为爱情《将爱情进行到底》电影主题曲", "陈奕迅 /王菲", 216),
            timed("因为爱情 (独唱版)", "覆予", 187),
        ];
        let ranked = rank("因为爱情", list);
        assert_eq!(ranked.iter().map(|t| t.names().1).collect::<Vec<_>>(), ["陈奕迅 /王菲", "覆予", "沈腾"]);
    }
}
