//! Choosing music: a song by its name or number, any at all, another one, or
//! songs in a language. For a mood a model gets songs to choose from; only it
//! knows what fits.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::time::timeout_at;

use super::Core;
use super::music::Found;
use super::shelves::Shelf;
use super::tools::{Outcome, Result};
use crate::music::library::{LocalTrack, bare, music_name};
use crate::music::online::Provider;
use crate::music::player::MusicAction;
use crate::music::web::Account;
use crate::sound;
use crate::util::{Fail, Res, Trouble, input, platform};

/// Songs a model looks over at once.
const SHOWN: usize = 120;
/// Songs of a source that are listed for somebody who asks what there is.
const LISTED: usize = 40;
/// Songs with another singer or title that a model may take instead.
const NEAR: usize = 10;
/// Other versions of the song that plays, which the user may want instead.
const VERSIONS: usize = 6;
/// Songs that keep the number under which a model has seen them.
const REMEMBERED: usize = 1000;
/// Songs that make it worth to pick one of them; from fewer one would hear the
/// same ones again and again.
const ENOUGH: usize = 5;
/// Songs that are tried before the next source gets its turn.
const TRIES: usize = 3;
/// Pages of music services are slow, and somebody waits.
const PATIENCE: Duration = Duration::from_secs(14);
/// So long a song is looked for, in all sources together.
const SEARCHING: Duration = Duration::from_secs(15);

/// What a model wants to be played. Empty fields were not mentioned.
#[derive(Default)]
pub(super) struct Wish<'a> {
    pub song: &'a str,
    pub artist: &'a str,
    pub mood: &'a str,
    pub language: &'a str,
    pub source: &'a str,
    pub ids: Vec<&'a str>,
    pub any: bool,
}

impl Wish<'_> {
    /// Whether a song is what was named. Services answer with anything, so
    /// whatever is only near is left to the model.
    fn fits(&self, song: &Found) -> bool {
        let (title, artist) = song.names();
        // A station has no singer, and was looked for by its name.
        let station = matches!(song, Found::Online(track) if track.provider == Provider::Radio);
        station
            || (self.song.is_empty() || is_named(self.song, title, artist))
                && (self.artist.is_empty() || is_by(self.artist, artist))
                && Tongue::named(self.language).is_none_or(|tongue| tongue.fits(title, artist))
    }
}

/// Whether these words are the title of a song, perhaps with the singer.
fn is_named(words: &str, title: &str, artist: &str) -> bool {
    let (wanted, name, singer) = (music_name(words), music_name(title), music_name(artist));
    let whole = [format!("{singer}{name}"), format!("{name}{singer}"), music_name(bare(title))];
    name.contains(&wanted) || whole.contains(&wanted) || sound::alike(bare(title), bare(words))
}

/// Whether somebody is the singer, or one of several.
fn is_by(wanted: &str, artist: &str) -> bool {
    let (one, all) = (music_name(wanted), music_name(artist));
    all.contains(&one) || !all.is_empty() && one.contains(&all) || sound::alike(wanted, artist)
}

/// The songs that models have seen in lists, with their numbers.
#[derive(Default)]
pub(super) struct Numbered {
    songs: VecDeque<Found>,
    /// Number of the first one.
    first: usize,
}

impl Numbered {
    fn add(&mut self, song: Found) -> String {
        if self.songs.len() >= REMEMBERED {
            self.songs.pop_front();
            self.first += 1;
        }
        self.songs.push_back(song);
        format!("s{}", self.first + self.songs.len())
    }

    fn get(&self, id: &str) -> Option<&Found> {
        let number: usize = id.trim().trim_start_matches(['s', 'S']).parse().ok()?;
        self.songs.get(number.checked_sub(self.first + 1)?)
    }
}

/// Languages that show in the letters of a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tongue {
    Chinese,
    English,
    Japanese,
    Korean,
    Foreign,
}

impl Tongue {
    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "中文" => Self::Chinese,
            "英文" => Self::English,
            "日文" => Self::Japanese,
            "韩文" => Self::Korean,
            "外语" => Self::Foreign,
            _ => return None,
        })
    }

    /// Whether a song has a name in this language.
    fn fits(self, title: &str, artist: &str) -> bool {
        let any = |text: &str, range: fn(char) -> bool| text.chars().any(range);
        let han = |c: char| ('\u{3400}'..='\u{9fff}').contains(&c);
        let kana = |c: char| ('\u{3040}'..='\u{30ff}').contains(&c);
        let hangul = |c: char| ('\u{ac00}'..='\u{d7af}').contains(&c);
        let other = any(title, kana) || any(title, hangul) || any(artist, kana) || any(artist, hangul);
        match self {
            Self::Chinese => any(title, han) && !other,
            Self::English => {
                title.contains(|c: char| c.is_ascii_alphabetic()) && !any(title, han) && !any(artist, han) && !other
            }
            Self::Japanese => any(title, kana) || any(artist, kana),
            Self::Korean => any(title, hangul) || any(artist, hangul),
            Self::Foreign => !any(title, han) && !any(artist, han),
        }
    }
}

pub(super) fn shuffle<T>(list: &mut [T]) {
    for last in (1..list.len()).rev() {
        list.swap(last, rand::random_range(0..=last));
    }
}

/// What a source finds before the time is over.
async fn in_time<T>(until: tokio::time::Instant, source: &str, looking: impl Future<Output = Res<T>>) -> Res<T> {
    let name = Shelf::of(source).map(Shelf::name).unwrap_or_default();
    let late = || platform(format!("{name}没有及时给出结果。"));
    timeout_at(until, looking).await.unwrap_or_else(|_| late())
}

impl Core {
    // ------------------------------------------------------ what was wished

    pub(super) async fn play_wish(&self, wish: Wish<'_>) -> Result {
        let view = self.state.lock().here();
        let source = if wish.source.is_empty() { "auto" } else { wish.source };
        self.expect_login(source)?;
        let tongue = Tongue::named(wish.language);
        let reply = match () {
            _ if !wish.ids.is_empty() => self.play_numbers(&wish.ids, &view).await?,
            _ if !wish.song.is_empty() || !wish.artist.is_empty() => {
                return self.play_named(&wish, source, &view).await;
            }
            _ if !wish.mood.is_empty() => return Ok(Outcome::Choose(self.candidates(tongue, source).await?)),
            _ => match tongue {
                Some(tongue) => self.play_language(tongue, source, &view).await?,
                None if wish.any || source != "auto" => self.surprise(source, &view).await?,
                None => return Err(Trouble::before(Fail::Input("请至少填一项；随便放一首就填 any".into()))),
            },
        };
        Ok(Outcome::Done(reply))
    }

    /// Look for a song by its names, in one source after another. Songs that
    /// are only near are given to the model, which may know better.
    async fn play_named(&self, wish: &Wish<'_>, source: &str, view: &str) -> Result {
        let query = format!("{} {}", wish.artist, wish.song).trim().to_string();
        let sources = self.sources(source)?;
        let (mut errors, mut near): (Vec<String>, Vec<Found>) = Default::default();
        let until = tokio::time::Instant::now() + SEARCHING;
        for source in &sources {
            let looking = async {
                self.expect_login(source)?;
                self.look_in(source, &query).await
            };
            // What the program has itself is found at once, so it gets its turn
            // even if the others took all the time.
            let own = matches!(source.as_str(), "local" | "radio");
            let songs = if own { looking.await } else { in_time(until, source, looking).await };
            let songs = match songs {
                Ok(songs) => songs,
                Err(e) => {
                    errors.push(e.to_string());
                    continue;
                }
            };
            let (mut fits, others): (Vec<Found>, Vec<Found>) = songs.into_iter().partition(|song| wish.fits(song));
            if fits.is_empty() {
                near.extend(others);
                continue;
            }
            if wish.song.is_empty() {
                // Whoever only names a singer does not want the present song again.
                if Some(fits[0].id()) == self.player.snapshot().track_id {
                    fits.rotate_left(1);
                }
            } else {
                // The song itself comes before a remix of it.
                let plain = |song: &Found| music_name(song.names().0) == music_name(wish.song);
                fits.sort_by_key(|song| (song.is_piece(), !plain(song)));
            }
            let versions = if wish.song.is_empty() { &[] } else { &fits[1..fits.len().min(VERSIONS + 1)] };
            let versions = versions.to_vec();
            // The library goes on by itself, a service with what it has found.
            let shelf = if source == "local" && fits.len() == 1 { Shelf::Local } else { Shelf::Found };
            if source != "local" {
                fits.extend(others);
            }
            match self.play_found(&fits, 0, view).await {
                Ok(reply) => {
                    if shelf == Shelf::Found {
                        self.state.lock().found = Arc::new(fits);
                    }
                    self.started(shelf, view);
                    let whole = self.whole_song(&query, &sources, view).await;
                    let reply = whole.unwrap_or(reply);
                    return Ok(if versions.is_empty() {
                        Outcome::Done(reply)
                    } else {
                        Outcome::Picked(reply, json!({"other_versions": self.numbered(versions)}))
                    });
                }
                Err(e) => errors.push(e.to_string()),
            }
        }
        errors.dedup();
        let missing = format!("没有找到“{query}”。{}", errors.join(" "));
        if near.is_empty() {
            return Err(Fail::Platform(missing).into());
        }
        near.truncate(NEAR);
        let next = "这些歌曲只是相近，还没有播放。确定其中一首就是用户要的，才用 ids 再调用一次 music_play。";
        Ok(Outcome::Choose(json!({"error": format!("{missing}{next}"), "songs": self.numbered(near)})))
    }

    /// Play songs a model has seen in a list, the first one now.
    async fn play_numbers(&self, ids: &[&str], view: &str) -> Res<String> {
        let songs: Vec<Found> = {
            let s = self.state.lock();
            ids.iter().filter_map(|id| s.numbered.get(id).cloned()).collect()
        };
        if songs.is_empty() {
            return input("没有这些编号，请先列出歌曲再选择。");
        }
        let reply = self.play_found(&songs, 0, view).await?;
        if songs.len() > 1 {
            self.state.lock().found = Arc::new(songs);
            self.started(Shelf::Found, view);
        }
        Ok(reply)
    }

    /// Songs in a language: the user's own ones first, because they are
    /// complete and start at once, then those in the lists of the services.
    async fn play_language(&self, tongue: Tongue, source: &str, view: &str) -> Res<String> {
        if matches!(source, "auto" | "local") {
            let mut songs = self.own_songs(Some(tongue)).await;
            let playing = self.player.snapshot().track_id;
            songs.retain(|t| Some(&t.id) != playing.as_ref());
            if !songs.is_empty() {
                let shown = songs.iter().cloned().map(Found::Local).collect();
                let reply = self.player.play_local(songs, 0).await?;
                self.state.lock().found = Arc::new(shown);
                self.started(Shelf::Found, view);
                return Ok(reply);
            }
        }
        for provider in self.known_providers(source)? {
            let Ok(list) = self.offered(provider).await else { continue };
            let fits = |i: &usize| {
                let (title, artist) = list[*i].names();
                tongue.fits(title, artist)
            };
            let places: Vec<usize> = self.whole_songs(&list).into_iter().filter(fits).collect();
            if let Ok((reply, _)) = self.try_songs(provider, &list, places, view).await {
                return Ok(reply);
            }
        }
        platform("没有找到这种语言的歌曲。")
    }

    /// Songs of which a model can pick those that fit a mood.
    async fn candidates(&self, tongue: Option<Tongue>, source: &str) -> Res<Value> {
        let mut songs: Vec<Found> = Vec::new();
        if matches!(source, "auto" | "local") {
            songs = self.own_songs(tongue).await.into_iter().map(Found::Local).collect();
        }
        if songs.is_empty() {
            for provider in self.known_providers(source)? {
                songs = self.offered(provider).await.unwrap_or_default();
                if !songs.is_empty() {
                    break;
                }
            }
        }
        if songs.is_empty() {
            return platform("这个来源里没有可以挑选的歌曲。");
        }
        songs.truncate(SHOWN);
        let more = if self.known_providers("auto")?.is_empty() {
            ""
        } else {
            "都不合适时，可以用 song 和 artist 点一首你知道的歌。"
        };
        let next = "还没有播放。请从候选歌曲中挑出符合要求的，用 ids 再调用一次 music_play。";
        Ok(json!({"error": format!("{next}{more}"), "songs": self.numbered(songs)}))
    }

    /// The library in a random order.
    async fn own_songs(&self, tongue: Option<Tongue>) -> Vec<LocalTrack> {
        self.player.rescan(Duration::from_secs(60)).await;
        let fits = |t: &&LocalTrack| tongue.is_none_or(|tongue| tongue.fits(&t.title, &t.artist));
        let mut songs: Vec<LocalTrack> = self.player.library.tracks().iter().filter(fits).cloned().collect();
        shuffle(&mut songs);
        songs
    }

    /// Services with songs that can be used without asking for an account.
    fn known_providers(&self, source: &str) -> Res<Vec<Provider>> {
        let usable = |name: &String| {
            let provider = Provider::parse(name).filter(|p| *p != Provider::Radio || source == "radio")?;
            self.expect_login(name).is_ok().then_some(provider)
        };
        Ok(self.sources(source)?.iter().filter_map(usable).collect())
    }

    /// Without a login the pages of a service find nothing, or only songs that
    /// do not play, and it takes them long to say so.
    pub(super) fn expect_login(&self, source: &str) -> Res<()> {
        match Provider::parse(source).filter(|provider| provider.is_web()) {
            Some(provider) if self.player.web.account(provider) != Account::SignedIn => {
                platform(format!("{}还没有登录，请在控制页的“音乐”中登录。", provider.label()))
            }
            _ => Ok(()),
        }
    }

    /// Rows for a model, each with a number to play it by.
    fn numbered(&self, songs: Vec<Found>) -> Vec<String> {
        let mut s = self.state.lock();
        let row = |song: Found| {
            let (title, about) = song.row(false);
            let id = s.numbered.add(song);
            format!("{id} {title}{}{about}", if about.is_empty() { "" } else { " - " })
        };
        songs.into_iter().map(row).collect()
    }

    /// What a source has, or its songs with some words in them.
    pub(super) async fn list_songs(&self, words: &str, source: &str) -> Result {
        let source = if source.is_empty() { "local" } else { source };
        self.sources(source)?;
        self.expect_login(source)?;
        let Some(shelf) = Shelf::of(source) else { return Err(Fail::Input("没有这个音源。".into()).into()) };
        let until = tokio::time::Instant::now() + SEARCHING;
        let songs: Vec<Found> = match shelf {
            Shelf::Online(provider) if words.is_empty() => in_time(until, source, self.offered(provider)).await?,
            Shelf::Online(provider) => in_time(until, source, self.search_provider(provider, words)).await?,
            _ if words.is_empty() => self.own_songs(None).await.into_iter().map(Found::Local).collect(),
            _ => self.player.find_local(words).await.into_iter().map(Found::Local).collect(),
        };
        if songs.is_empty() {
            let what = if words.is_empty() { "歌曲".into() } else { format!("“{words}”") };
            return Err(Fail::Platform(format!("{}里没有找到{what}。", shelf.name())).into());
        }
        let count = songs.len();
        let saved = self.config().stations.len();
        let rows = self.numbered(songs.into_iter().take(LISTED).collect());
        let mut answer = json!({"source": shelf.name(), "count": count, "songs": rows});
        if rows.len() < count {
            answer["note"] = json!(format!("只列出了其中 {} 首", rows.len()));
        }
        if shelf == Shelf::Online(Provider::Radio) && words.is_empty() {
            answer["note"] = json!(format!("前 {saved} 个是用户收藏的电台，其余是热门电台"));
        }
        Ok(Outcome::Found(answer))
    }

    // ------------------------------------------------------------- playback

    /// Playback control. Whatever does not succeed is an error, so that
    /// nobody tells the user otherwise.
    pub(super) async fn steer(&self, action: &str, count: isize, seconds: f64) -> Result {
        let view = self.state.lock().here();
        let idle = self.player.is_idle();
        let reply = match action {
            "next" | "previous" if idle => {
                match self.player.play_beside(if action == "next" { count } else { -count }).await {
                    Some(Ok(reply)) => {
                        self.state.lock().song_started(&view);
                        reply
                    }
                    _ => self.play_anything("auto", &view).await?,
                }
            }
            "next" if count == 1 => self.another_song(&view).await?,
            "next" => match self.player.skip(count).await? {
                Some(reply) => reply,
                None => self.surprise("auto", &view).await?,
            },
            "previous" => match self.player.skip(-count).await? {
                Some(reply) => reply,
                None => return Err(Fail::Platform("前面没有这么多首歌。".into()).into()),
            },
            "resume" if idle => self.play_anything("auto", &view).await?,
            "resume" => self.player.order(MusicAction::Resume).await?,
            "pause" => self.player.order(MusicAction::Pause).await?,
            "stop" => {
                self.cancel_search();
                self.player.order(MusicAction::Stop).await?
            }
            "restart" => {
                self.player.go(0.0, Some(0.0)).await?;
                "好的，从头播放。".into()
            }
            _ => {
                let at = self.player.go(seconds, None).await? as u32;
                let minutes = if at >= 60 { format!("{}分", at / 60) } else { String::new() };
                format!("已{}到{minutes}{}秒。", if seconds > 0.0 { "快进" } else { "后退" }, at % 60)
            }
        };
        Ok(Outcome::Done(reply))
    }

    // -------------------------------------------------------- any, another

    /// Play something from the first source that has enough to choose from.
    /// Songs that can be heard as a whole come first, wherever they are.
    pub(super) async fn surprise(&self, source: &str, view: &str) -> Res<String> {
        let chosen = self.state.lock().source;
        let (mut problem, mut trial, mut few) = (None, None, Vec::new());
        for name in self.sources(source)? {
            let Some(provider) = Provider::parse(&name) else {
                self.player.rescan(Duration::from_secs(60)).await;
                match self.player.play_random().await {
                    Some(Ok(reply)) => {
                        self.started(Shelf::Local, view);
                        return Ok(reply);
                    }
                    Some(Err(e)) => problem = Some(e),
                    None => {}
                }
                continue;
            };
            if source == "auto" && chosen != Some(provider.key()) && self.expect_login(&name).is_err() {
                continue;
            }
            match self.offered(provider).await {
                Ok(list) => {
                    let whole = self.whole_songs(&list);
                    if whole.len() >= ENOUGH || provider == Provider::Radio && !list.is_empty() {
                        match self.try_songs(provider, &list, whole, view).await {
                            Ok((reply, false)) => return Ok(reply),
                            Ok((reply, true)) => trial = Some(reply),
                            Err(e) => problem = Some(e),
                        }
                    } else {
                        few.push((provider, list, whole));
                    }
                }
                Err(e) => problem = Some(e),
            }
        }
        for (provider, list, whole) in few {
            let any = if whole.is_empty() { (0..list.len()).collect() } else { whole };
            match self.try_songs(provider, &list, any, view).await {
                Ok((reply, _)) => return Ok(reply),
                Err(e) => problem = Some(e),
            }
        }
        match (trial, problem) {
            (Some(reply), _) => Ok(reply),
            (None, Some(e)) => Err(e),
            (None, None) => platform("还没有可以播放的音乐。请在控制页的“音乐”中选择文件夹，或添加其他音源。"),
        }
    }

    /// Places of the songs that can be heard as a whole, as far as it is known.
    fn whole_songs(&self, list: &[Found]) -> Vec<usize> {
        let whole = |song: &Found| match song {
            Found::Online(track) => self.player.web.plays_whole(track),
            Found::Local(_) => true,
        };
        (0..list.len()).filter(|i| whole(&list[*i])).collect()
    }

    /// Start one of these songs, if possible one that is more than a trial.
    /// Tells also whether it is only that.
    async fn try_songs(
        &self, provider: Provider, list: &[Found], mut places: Vec<usize>, view: &str,
    ) -> Res<(String, bool)> {
        // The user's own station is the first of the list.
        if provider != Provider::Radio {
            shuffle(&mut places);
        }
        let begin = Instant::now();
        let (mut trial, mut problem) = (None, None);
        for index in places.into_iter().take(TRIES) {
            if begin.elapsed() > PATIENCE {
                break;
            }
            match self.play_found(list, index, view).await {
                Ok(reply) => {
                    self.started(Shelf::Online(provider), view);
                    if !self.player.snapshot().trial {
                        return Ok((reply, false));
                    }
                    trial = Some(reply);
                }
                Err(e) => {
                    let login = e.to_string().contains("需要登录");
                    problem = Some(e);
                    if login {
                        break;
                    }
                }
            }
        }
        match (trial, problem) {
            (Some(reply), _) => Ok((reply, true)),
            (None, Some(e)) => Err(e),
            (None, None) => Err(Fail::Platform(format!("{}没有可以播放的歌曲。", provider.label()))),
        }
    }

    /// The next song of the list for a key, and after the last one any other.
    pub(super) async fn next_by_key(&self, view: &str) -> Res<()> {
        if self.player.is_idle() || self.player.has_following() {
            self.player.command(MusicAction::Next).await;
            return Ok(());
        }
        self.surprise("auto", view).await.map(drop)
    }

    /// Another song than the present one. The list goes on as long as it has
    /// more than trials; then it may be any other.
    async fn another_song(&self, view: &str) -> Res<String> {
        let begin = Instant::now();
        let before = self.player.snapshot().track_id;
        let mut step = 1;
        for _ in 0..TRIES {
            if !self.player.has_next() || begin.elapsed() > PATIENCE {
                break;
            }
            match self.player.skip(step).await {
                Ok(Some(reply)) => {
                    let now = self.player.snapshot();
                    if now.track_id != before && !now.trial {
                        return Ok(reply);
                    }
                    step = 1;
                }
                Ok(None) => break,
                // Perhaps the one behind it can be played.
                Err(_) => step += 1,
            }
        }
        self.surprise("auto", view).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::music::online::OnlineTrack;

    #[tokio::test]
    async fn nobody_waits_long_for_a_source() {
        let until = tokio::time::Instant::now() + Duration::from_millis(20);
        let late = in_time(until, "qq", std::future::pending::<Res<()>>()).await.unwrap_err();
        assert_eq!(late.to_string(), "QQ 音乐没有及时给出结果。");
        assert_eq!(in_time(until, "qq", async { Ok(7) }).await.unwrap(), 7, "what is there at once is taken");
    }

    #[test]
    fn languages_show_in_the_names() {
        for (title, artist, fits) in [
            ("晴天", "周杰伦", [true, false, false, false, false]),
            ("Dream It Possible", "Delacey", [false, true, false, false, true]),
            ("Always Online", "林俊杰", [false, false, false, false, false]),
            ("さくら", "森山直太朗", [false, false, true, false, false]),
            ("연애의 조건", "BESTie", [false, false, false, true, true]),
        ] {
            let all = ["中文", "英文", "日文", "韩文", "外语"].map(|name| Tongue::named(name).unwrap());
            assert_eq!(all.map(|tongue| tongue.fits(title, artist)), fits, "{title}");
        }
        assert_eq!(Tongue::named(""), None);
    }

    #[test]
    fn a_named_song_is_not_just_any() {
        let online = |title: &str, artist: &str| Found::Online(OnlineTrack::new(Provider::Qq, title, artist, title));
        let fits = |song: &str, artist: &str, title: &str, singer: &str| {
            Wish { song, artist, ..Default::default() }.fits(&online(title, singer))
        };
        assert!(fits("晴天", "周杰伦", "晴天 (Live)", "周杰伦"));
        assert!(fits("因为爱情", "王菲", "因为爱情", "陈奕迅/王菲"));
        assert!(fits("晴天 周杰伦", "", "晴天", "周杰伦"));
        assert!(fits("秦天", "周杰轮", "晴天", "周杰伦"), "misheard");
        assert!(fits("", "Beyond乐队", "海阔天空", "Beyond"));
        assert!(!fits("晴天", "周杰伦", "晴天", "孙燕姿") && !fits("时光机", "", "时间都去哪儿了", "王铮亮"));
        assert!(!fits("晴天", "周杰伦", "晴天", ""), "a file without a singer is only near");
        let song = online("Yesterday", "The Beatles");
        assert!(Wish { artist: "The Beatles", language: "英文", ..Default::default() }.fits(&song));
        assert!(!Wish { artist: "The Beatles", language: "日文", ..Default::default() }.fits(&song));
    }

    #[test]
    fn songs_keep_their_numbers() {
        let song = |title: usize| Found::Online(OnlineTrack::new(Provider::Qq, &title.to_string(), "", "x"));
        let mut all = Numbered::default();
        let ids: Vec<String> = (0..REMEMBERED + 5).map(|i| all.add(song(i))).collect();
        assert_eq!((ids[0].as_str(), ids[REMEMBERED + 4].as_str()), ("s1", "s1005"));
        assert_eq!(all.get("s1005"), Some(&song(REMEMBERED + 4)));
        assert_eq!(all.get(" S6"), Some(&song(5)));
        assert!(
            all.get("s5").is_none()
                && all.get("s0").is_none()
                && all.get("晴天").is_none()
                && all.get("s9999").is_none()
        );
    }
}
