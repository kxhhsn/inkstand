//! Applications on the screens, on the control page and for the assistant.

mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use common::{Bench, last_reply};
use inkstand::apps::package::{Package, zip};
use serde_json::{Value, json};

const REMOTE: &str = "AA:BB:CC:DD:EE:FF";
const SCREEN: &str = "aaaa00000001";
/// The sign in the header of the start page.
const CORNER: (i32, i32) = (910, 40);

/// The first application of this project, as it is published.
fn packed_2048() -> Vec<u8> {
    Package::from_folder(Path::new("apps/2048")).unwrap().pack()
}

/// What a screen shows and does if the object in `main.js` can do it all.
const VIEW: &str = "export default {
    draw(g) { this.main.draw(g); }, card(g) { this.main.card(g); }, key(name) { return this.main.key?.(name); },
    touch(x, y) { this.main.touch?.(x, y); }, swipe(to) { this.main.swipe?.(to); } };";

/// One with this manifest, whose `main` does everything.
fn packed(id: &str, change: Value, main: &str) -> Vec<u8> {
    let mut manifest = json!({"id": id, "name": "样例", "version": "1.0", "screens": {"papers3": {}}});
    manifest.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
    let icon = std::fs::read("apps/template/icon.png").unwrap();
    let mut files = vec![
        ("app.json".to_string(), manifest.to_string().into_bytes()),
        ("main.js".into(), main.into()),
        ("icon.png".into(), icon),
    ];
    let screens = manifest["screens"].as_object().unwrap().keys();
    files.extend(screens.map(|name| (format!("{name}.js"), VIEW.as_bytes().to_vec())));
    if change["page"].is_string() {
        files.push(("page.html".into(), b"<h1>Settings</h1>".to_vec()));
    }
    zip(&files)
}

/// Settings that arrange the start page of the large screens.
fn on_papers3(board: Value) -> Value {
    json!({"boards": {"papers3": board}})
}

struct Desk(Bench);

impl Desk {
    /// A running program with a large screen that somebody looks at.
    async fn new(settings: Value) -> Self {
        Self::with(Bench::new(settings).await).await
    }

    async fn with(bench: Bench) -> Self {
        bench.core.set_config(&json!({"screens": [{"id": SCREEN}]})).unwrap();
        tokio::spawn(bench.core.clone().run());
        let desk = Self(bench);
        desk.picture().await;
        desk
    }

    async fn install(&self, data: Vec<u8>) -> (axum::http::StatusCode, Value) {
        let headers = [("content-type", "application/octet-stream")];
        let request = axum::http::Request::builder().method("POST").uri("/api/apps/install");
        let mut request = request.header("host", "127.0.0.1:8765").header(headers[0].0, headers[0].1);
        request
            .extensions_mut()
            .unwrap()
            .insert(axum::extract::ConnectInfo(std::net::SocketAddr::new("127.0.0.1".parse().unwrap(), 50000)));
        let request = request.body(axum::body::Body::from(data)).unwrap();
        let answer = tower::ServiceExt::oneshot(inkstand::server::router(self.0.app.clone()), request).await.unwrap();
        let status = answer.status();
        let body = axum::body::to_bytes(answer.into_body(), 1 << 20).await.unwrap();
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    /// The picture of the screen, and what it is told beside that.
    async fn picture(&self) -> (axum::http::HeaderMap, Vec<u8>) {
        let about = [("user-agent", "InkstandFirmware/1.0"), ("x-paper-id", SCREEN)];
        let path = "/api/screen.png?after=-1";
        let (status, headers, body) = self.0.request("GET", path, Value::Null, "192.168.1.50", &about).await;
        assert_eq!(status, 200);
        (headers, body)
    }

    async fn touch(&self, body: Value) {
        let about = [("x-paper-id", SCREEN)];
        let (status, ..) = self.0.request("POST", "/api/touch", body, "192.168.1.50", &about).await;
        assert_eq!(status, 200);
        tokio::time::sleep(Duration::from_millis(30)).await;
    }

    async fn tap(&self, (x, y): (i32, i32)) {
        self.touch(json!({"x": x, "y": y})).await;
    }

    async fn state(&self) -> Value {
        self.0.api("GET", "/api/state", Value::Null).await.1
    }

    async fn page(&self) -> String {
        self.state().await["page"].as_str().unwrap().to_string()
    }

    async fn press(&self, key: &str) {
        self.0.core.on_key(REMOTE, key, 1);
        self.0.core.on_key(REMOTE, key, 0);
        tokio::time::sleep(Duration::from_millis(40)).await;
    }

    async fn change(&self, body: Value) -> (axum::http::StatusCode, Value) {
        self.0.api("POST", "/api/apps", body).await
    }

    async fn until(&self, what: &str, test: impl AsyncFn(&Self) -> bool) {
        let end = Instant::now() + Duration::from_secs(5);
        while !test(self).await {
            assert!(Instant::now() < end, "{what}");
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    }

    fn status(&self, id: &str) -> String {
        self.0.core.apps.status(id)
    }
}

/// The ids of the applications in their order, those that are off in brackets.
fn order(state: &Value) -> String {
    let one = |app: &Value| {
        let id = app["id"].as_str().unwrap();
        if app["on"] == true { id.to_string() } else { format!("({id})") }
    };
    state["apps"].as_array().unwrap().iter().map(one).collect::<Vec<_>>().join(" ")
}

#[tokio::test(flavor = "multi_thread")]
async fn the_start_page_leads_to_all_applications() {
    let d = Desk::new(json!({"remotes": [{"address": REMOTE, "name": "遥控器"}]})).await;
    d.tap(CORNER).await;
    assert_eq!(d.page().await, "apps");
    // The second of five beside each other.
    d.tap((300, 180)).await;
    assert_eq!(d.page().await, "weather");
    d.press("KEY_BACK").await;
    assert_eq!(d.page().await, "apps", "back to where it was opened");
    d.press("KEY_BACK").await;
    assert_eq!(d.page().await, "home");
    // The same with keys: the sign stands above the cards.
    for key in ["KEY_UP", "KEY_ENTER"] {
        d.press(key).await;
    }
    assert_eq!(d.page().await, "apps");
    for key in ["KEY_RIGHT", "KEY_RIGHT", "KEY_ENTER"] {
        d.press(key).await;
    }
    assert_eq!(d.page().await, "calendar", "two further than the weather");
    d.press("KEY_HOME").await;
    d.press("KEY_COMPOSE").await;
    assert_eq!(d.page().await, "apps", "the key for the menu");
    d.tap((40, 40)).await;
    assert_eq!(d.page().await, "home");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_game_is_installed_and_played() {
    let d = Desk::new(json!({"remotes": [{"address": REMOTE, "name": "遥控器"}]})).await;
    assert!(!d.picture().await.0.contains_key("x-swipes"));
    let (status, answer) = d.install(packed_2048()).await;
    assert_eq!((status.as_u16(), &answer["id"]), (200, &json!("2048")));
    let state = d.state().await;
    assert_eq!(order(&state), "assets weather music calendar clock 2048");
    let row = &state["apps"][5];
    assert_eq!((&row["name"], &row["version"], &row["own"]), (&json!("2048"), &json!("1.0"), &json!(false)));
    let (status, headers, icon) = d.0.request("GET", "/api/apps/2048/icon", Value::Null, "127.0.0.1", &[]).await;
    assert!(status == 200 && headers["content-type"] == "image/svg+xml" && icon.starts_with(b"<svg"));

    d.tap(CORNER).await;
    d.tap((118, 400)).await;
    assert_eq!(d.page().await, "app:2048");
    // The screen waits for the first picture instead of showing none.
    let (headers, first) = d.picture().await;
    assert_eq!(headers["x-swipes"], "1");
    assert!(d.status("2048").starts_with("分数 0，最大的方块是 "));
    // A swipe is not a touch, and a touch beside the buttons is nothing.
    d.tap((200, 300)).await;
    assert_eq!(d.picture().await.1, first);
    d.until("a move by touch", async |d| {
        for to in [[100, 300], [300, 100], [500, 300], [300, 500]] {
            d.touch(json!({"x": 300, "y": 300, "to": to})).await;
        }
        !d.status("2048").starts_with("分数 0")
    })
    .await;
    let points = d.status("2048");
    d.until("a move by key", async |d| {
        for key in ["KEY_LEFT", "KEY_UP", "KEY_RIGHT", "KEY_DOWN"] {
            d.press(key).await;
        }
        d.status("2048") != points
    })
    .await;
    // The page of the game has the usual header.
    d.tap((480, 40)).await;
    assert_eq!(d.page().await, "clock");
    d.0.core.action("", "app:2048", false).await.unwrap();
    d.tap((40, 40)).await;
    assert_eq!(d.page().await, "home");
    // What was reached is still there, also in a new version.
    let points = d.status("2048");
    d.install(packed_2048()).await;
    d.0.core.action("", "app:2048", false).await.unwrap();
    d.picture().await;
    d.until("the board is kept", async |d| d.status("2048") == points).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_card_on_the_start_page_belongs_to_the_application() {
    let d = Desk::new(json!({})).await;
    let main = "export default { draw(g) {}, card(g) { g.rect(0, 0, g.width, g.height); } }";
    d.install(packed("black", json!({"screens": {"papers3": {"card": true}}}), main)).await;
    d.install(packed("plain", json!({}), "export default { draw(g) {} }")).await;
    let home = on_papers3(json!({"home": [{"type": "app:black"}, {"type": "app:plain"}, {"type": "apps"}]}));
    assert_eq!(d.0.api("POST", "/api/config", home).await.0, 200);
    let black = |png: &[u8]| {
        let picture = image::load_from_memory(png).unwrap().to_luma8();
        [(200, 300), (760, 480), (760, 200)].map(|(x, y)| picture.get_pixel(x, y).0[0] == 0)
    };
    d.until("the card is drawn", async |d| black(&d.picture().await.1)[0]).await;
    d.tap((760, 200)).await;
    assert_eq!(d.page().await, "app:plain");
    d.tap((40, 40)).await;
    d.tap((760, 480)).await;
    assert_eq!(d.page().await, "apps");
    // One that is gone leaves the start page, the idle page and the screens.
    let mut everywhere = json!({"screens": [{"id": SCREEN, "show": "app:black"}]});
    everywhere["boards"] = json!({"papers3": {"idle_page": "app:black"}, "note4": {"home": [{"type": "app:black"}], "idle_page": "app:black"}});
    assert_eq!(d.0.api("POST", "/api/config", everywhere).await.0, 200);
    d.picture().await;
    assert_eq!(d.change(json!({"operation": "remove", "id": "black"})).await.0, 200);
    let config = &d.state().await["config"];
    let left = json!({"papers3": {"home": [{"type": "app:plain"}, {"type": "apps"}], "idle_page": "", "idle_minutes": 10},
        "note4": {"home": [{"type": "apps"}], "idle_page": "", "idle_minutes": 10}});
    assert_eq!((&config["boards"], &config["screens"][0]["show"]), (&left, &json!("")));
    d.picture().await;
}

/// An application stands only on screens it is made for, and each kind of
/// screens is arranged on its own.
#[tokio::test(flavor = "multi_thread")]
async fn every_kind_of_screens_has_a_start_page_of_its_own() {
    const NOTE: &str = "note4-0a1b2c3d4e5f";
    let d = Desk::new(json!({})).await;
    let note = json!({"id": NOTE, "show": "own", "note4": {"address": "127.0.0.1", "on": false}});
    let main = "export default { draw(g) { g.rect(0, 0, 9, 9); } }";
    for (id, screens) in [
        ("large", json!({"papers3": {}})),
        ("small", json!({"note4": {}})),
        ("both", json!({"papers3": {}, "note4": {}})),
    ] {
        d.install(packed(id, json!({"screens": screens, "name": id}), main)).await;
    }
    let all = ["weather", "app:large", "app:small", "app:both", "music"];
    let home: Vec<Value> = all.iter().map(|kind| json!({"type": kind})).collect();
    let set = async |change: Value| assert_eq!(d.0.api("POST", "/api/config", change).await.0, 200);
    let boards = json!({"papers3": {"home": home}, "note4": {"home": home}});
    set(json!({"screens": [{"id": SCREEN}, note], "boards": boards})).await;
    // One of the five has no place, so that all others have one.
    let places = async || {
        let panels = d.state().await["panels"].clone();
        let one =
            |panel: &Value| (panel["id"].as_str().unwrap().to_string(), panel["places"].as_array().unwrap().len());
        panels.as_array().unwrap().iter().map(one).collect::<Vec<_>>()
    };
    assert_eq!(places().await, [("papers3".to_string(), 4), ("note4".to_string(), 4)]);
    let open = async |screen: &str, id: &str| {
        let body = json!({"screen": screen, "action": format!("app:{id}")});
        d.0.api("POST", "/api/action", body).await
    };
    for (screen, id, fits) in
        [("", "large", true), ("", "small", false), (NOTE, "small", true), (NOTE, "large", false), (NOTE, "both", true)]
    {
        let (status, answer) = open(screen, id).await;
        assert_eq!(status == 200, fits, "{id} on {screen:?}: {answer}");
        assert!(fits || answer["error"].as_str().unwrap().contains("没有适配"), "{answer}");
    }
    // The assistant is told the same.
    let trouble = d.0.fail("show_page", json!({"page": "app", "item": "small"})).await;
    assert!(trouble["error"].as_str().unwrap().contains("没有适配"), "{trouble}");
    // Only one of them is arranged anew.
    let picture = async |kind: &str| {
        let path = format!("/api/preview.png?home={kind}");
        let png = d.0.request("GET", &path, Value::Null, "127.0.0.1", &[]).await.2;
        image::load_from_memory(&png).unwrap().to_luma8()
    };
    assert_eq!((picture("papers3").await.dimensions(), picture("note4").await.dimensions()), ((960, 540), (400, 300)));
    set(json!({"boards": {"note4": {"home": [{"type": "app:large"}]}}})).await;
    assert_eq!(d.state().await["config"]["boards"]["papers3"]["home"], json!(home));
    // Nothing of it can be shown there, so the way to all of them is.
    assert_eq!(places().await, [("papers3".to_string(), 4), ("note4".to_string(), 1)]);
    let nothing = json!({"boards": {"note4": {"home": []}}});
    assert_eq!(d.0.api("POST", "/api/config", nothing).await.0, 400);
    // Another main screen does not stay with what it cannot show.
    for (id, left) in [("both", "app:both"), ("large", "home")] {
        set(json!({"main_screen": SCREEN})).await;
        assert_eq!(open("", id).await.0, 200);
        set(json!({"main_screen": NOTE})).await;
        assert_eq!(d.page().await, left, "{id}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn whoever_is_switched_off_is_shown_nowhere() {
    let d = Desk::new(on_papers3(json!({"home": [{"type": "weather"}, {"type": "music"}]}))).await;
    d.install(packed_2048()).await;
    d.0.core.action("", "app:2048", false).await.unwrap();
    assert_eq!(d.page().await, "app:2048");
    let apps = json!([{"id": "2048", "on": false}, {"id": "clock", "on": true}, {"id": "weather", "on": false},
        {"id": "music", "on": true}]);
    assert_eq!(d.0.api("POST", "/api/config", json!({"apps": apps})).await.0, 200);
    let state = d.state().await;
    assert_eq!(order(&state), "(2048) clock (weather) music assets calendar");
    assert_eq!(state["page"], "home", "it was in front of somebody");
    assert_eq!(state["config"]["boards"]["papers3"]["home"], json!([{"type": "music"}]));
    for (action, name) in [("open_weather", "天气"), ("app:2048", "2048")] {
        let error = d.0.core.action("", action, false).await.unwrap_err().to_string();
        assert!(error.contains(name) && error.contains("没有启用"), "{error}");
    }
    assert!(d.0.core.action("", "app:nothing", false).await.unwrap_err().to_string().contains("没有安装"));
    // The clock is the first one now.
    d.tap(CORNER).await;
    d.tap((118, 180)).await;
    assert_eq!(d.page().await, "clock");
    for bad in [
        json!([{"id": "a b", "on": true}]),
        json!([{"id": "a"}]),
        json!("a"),
        json!([{"id": "a", "on": true}, {"id": "a", "on": true}]),
    ] {
        assert_eq!(d.0.api("POST", "/api/config", json!({"apps": bad})).await.0, 400);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn settings_and_files_are_changed_on_the_control_page() {
    let d = Desk::new(json!({})).await;
    let manifest = json!({"page": "page.html", "network": ["api.example.com"],
        "uploads": {"label": "图片", "accept": "image/*"},
        "settings": [{"key": "word", "label": "文字", "type": "text", "default": "甲"},
            {"key": "code", "label": "密钥", "type": "secret"}]});
    let main = "export default { start(app) { this.app = app; }, draw(g) {},
        status() { return `${this.app.settings.word} ${this.app.settings.code} ${this.app.files.list().map(f => f.name)}`; } }";
    d.install(packed("sample", manifest, main)).await;
    d.0.core.action("", "app:sample", false).await.unwrap();
    d.picture().await;
    let details = |answer: (axum::http::StatusCode, Value)| answer.1;
    let first = details(d.0.api("GET", "/api/apps/sample", Value::Null).await);
    assert_eq!(
        (&first["values"], &first["page"]),
        (&json!({"word": "甲", "code": {"configured": false}}), &json!(true))
    );
    let change = json!({"operation": "settings", "id": "sample", "values": {"word": "乙", "code": "geheim"}});
    assert_eq!(d.change(change).await.0, 200);
    let wrong = json!({"operation": "settings", "id": "sample", "values": {"word": 5}});
    assert_eq!(d.change(wrong).await.0, 400);
    let headers = [("content-type", "application/octet-stream")];
    let path = "/api/apps/sample/files/%E7%8C%AB.gif";
    assert_eq!(d.0.request("POST", path, json!([1, 2]), "127.0.0.1", &headers).await.0, 200);
    d.until("the application knows", async |d| d.status("sample") == "乙 geheim 猫.gif").await;
    let now = details(d.0.api("GET", "/api/apps/sample", Value::Null).await);
    assert_eq!(now["files"], json!([{"name": "猫.gif", "size": 5}]));
    assert!(!now.to_string().contains("geheim"), "a secret stays here");
    assert_eq!(d.0.request("GET", path, Value::Null, "127.0.0.1", &[]).await.2, b"[1,2]");
    assert_eq!(
        d.0.request("GET", "/api/apps/sample/files/..%2Fsettings.json", Value::Null, "127.0.0.1", &[]).await.0,
        404
    );
    // Its own page may draw, but it reaches nothing.
    let (_, headers, page) = d.0.request("GET", "/api/apps/sample/page", Value::Null, "127.0.0.1", &[]).await;
    let policy = headers["content-security-policy"].to_str().unwrap();
    assert!(policy.starts_with("sandbox allow-scripts") && policy.contains("default-src 'none'"));
    assert!(!policy.contains("allow-same-origin") && String::from_utf8(page).unwrap().contains("<h1>Settings"));
    // Other devices cannot do any of this.
    for path in ["/api/apps/sample", "/api/apps/sample/page", "/api/apps/sample/files/a"] {
        assert_eq!(d.0.request("GET", path, Value::Null, "192.168.1.50", &[]).await.0, 403, "{path}");
    }
    assert_eq!(d.change(json!({"operation": "delete_file", "id": "sample", "name": "猫.gif"})).await.0, 200);
    d.until("the file is gone", async |d| d.status("sample") == "乙 geheim ").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn one_that_fails_can_be_started_again() {
    let d = Desk::new(json!({"remotes": [{"address": REMOTE, "name": "遥控器"}]})).await;
    let main = "export default { start(app) { this.app = app; this.n = app.storage.get('n', 0) + 1; app.storage.set('n', this.n); },
        draw(g) { if (this.n === 1) throw new Error('no picture'); }, status() { return `${this.n}`; } }";
    d.install(packed("rough", json!({}), main)).await;
    d.0.core.action("", "app:rough", false).await.unwrap();
    d.picture().await;
    let row = d.state().await["apps"][5].clone();
    assert_eq!((&row["id"], &row["trouble"]), (&json!("rough"), &json!("Error: no picture")));
    let details = d.0.api("GET", "/api/apps/rough", Value::Null).await.1;
    assert!(details["lines"][0].as_str().unwrap().contains("main.js:2"), "{details}");
    d.press("KEY_ENTER").await;
    d.until("it goes on", async |d| d.status("rough") == "2").await;
    assert_eq!(d.state().await["apps"][5]["trouble"], Value::Null);
}

/// It asks for something at every moment, also while others wait for its end.
#[tokio::test(flavor = "multi_thread")]
async fn one_that_is_always_busy_disturbs_nobody() {
    let d = Desk::new(on_papers3(json!({"home": [{"type": "app:busy"}, {"type": "weather"}]}))).await;
    let main = "export default { start(app) { this.app = app; this.n = 0; app.every(20, () => { this.n++; app.dashboard(); }); },
        draw(g) { for (let i = 0; i < 50; i++) this.app.dashboard(); g.rect(0, 0, this.n % 900, 90); },
        card(g) { this.draw(g); }, minute() { this.app.exit(); } }";
    let manifest =
        json!({"uses": ["weather", "music", "quotes"], "screens": {"papers3": {"card": true}}, "background": true});
    d.install(packed("busy", manifest, main)).await;
    let work = async {
        for i in 0..40 {
            d.0.core.action("", ["app:busy", "home", "open_apps", "app:busy", "back"][i % 5], false).await.unwrap();
            d.picture().await;
            match i % 7 {
                1 => d.0.core.apps.restart("busy"),
                3 => d.0.core.apps.minute(),
                5 => assert_eq!(
                    d.0.api("POST", "/api/config", on_papers3(json!({"idle_minutes": 1 + i % 9}))).await.0,
                    200
                ),
                _ => {}
            }
        }
        d.change(json!({"operation": "remove", "id": "busy", "everything": true})).await.0
    };
    let begin = Instant::now();
    assert_eq!(tokio::time::timeout(Duration::from_secs(40), work).await.expect("nobody waits for ever"), 200);
    assert!(begin.elapsed() < Duration::from_secs(20), "{:?}", begin.elapsed());
}

/// The words of a conversation appear where the application wants them.
#[tokio::test(flavor = "multi_thread")]
async fn a_conversation_leaves_its_place_to_an_application() {
    // The answer takes as long as it does for a listener.
    let d = Desk::with(Bench::in_real_time(json!({})).await).await;
    let main = |talk| {
        let manifest = json!({"screens": {"papers3": {"talk": talk}}, "tools": [{"name": "say", "description": "x"}]});
        let main = "export default { start(app) { this.app = app; }, heard: [], talk() { if (this.app.talk) this.heard.push(this.app.talk.reply); },
            draw(g) { g.rect(0, 0, 900, 400); }, status() { return this.heard.join('|'); } }";
        packed("pet", manifest, main)
    };
    for (talk, stays) in [(true, true), (false, false)] {
        d.install(main(talk)).await;
        d.0.core.action("", "app:pet", false).await.unwrap();
        d.picture().await;
        let black = |png: &[u8]| image::load_from_memory(png).unwrap().to_luma8().get_pixel(300, 300).0[0] == 0;
        assert!(black(&d.picture().await.1));
        d.0.mock.talk("汪汪。");
        // A screen asks again as soon as anything is different.
        let over = std::sync::atomic::AtomicBool::new(false);
        let (seen, always) = tokio::join!(
            async {
                let seen = d.0.say("你好").await;
                over.store(true, std::sync::atomic::Ordering::Relaxed);
                seen
            },
            async {
                let mut always = true;
                while !over.load(std::sync::atomic::Ordering::Relaxed) {
                    always &= black(&d.picture().await.1);
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                always
            }
        );
        assert_eq!((last_reply(&seen), always), ("汪汪。", stays), "{talk}");
        assert_eq!(d.status("pet").contains("汪汪。"), talk, "{}", d.status("pet"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_assistant_opens_applications_and_uses_what_they_offer() {
    // An answer has to stay long enough to be seen from another thread.
    let d = Desk::with(Bench::in_real_time(json!({})).await).await;
    d.install(packed_2048()).await;
    assert_eq!(d.0.act("show_page", json!({"page": "app", "item": "2048"})).await, "好的，已打开“2048”。");
    assert_eq!(d.page().await, "app:2048");
    let trouble = d.0.fail("show_page", json!({"page": "app", "item": "贪吃蛇"})).await;
    assert!(trouble["error"].as_str().unwrap().contains("没有应用“贪吃蛇”"), "{trouble}");
    assert_eq!(d.0.act("app_2048_restart", json!({})).await, "好的，已重新开始一局 2048。");
    d.0.mock.act("app_2048_move", json!({"direction": "left", "times": 2}));
    d.0.mock.reply("移好了。");
    assert_eq!(last_reply(&d.0.say("往左移两次").await), "移好了。");
    let results = d.0.mock.results();
    let data = &results.last().unwrap()["data"];
    assert_eq!((data["board"].as_array().unwrap().len(), data["over"].as_bool()), (4, Some(false)), "{data}");
    // The page of tools knows them as well.
    let tools = d.0.api("GET", "/api/tools", Value::Null).await.1;
    let own = tools["tools"].as_array().unwrap().iter().find(|tool| tool["name"] == "app_2048_move").unwrap().clone();
    assert_eq!((&own["group"], &own["title"]), (&json!("apps"), &json!("2048：移动方块")));
}

/// Everything in the folder `apps` can be published.
#[test]
fn all_applications_of_this_project_are_complete() {
    let mut count = 0;
    for entry in std::fs::read_dir("apps").unwrap().flatten() {
        let package = Package::from_folder(&entry.path()).unwrap_or_else(|e| panic!("{:?}: {e}", entry.path()));
        let (manifest, folder) = (&package.manifest, entry.file_name().into_string().unwrap());
        assert!(manifest.trouble().is_none(), "{folder} needs a later version");
        assert!(folder == "template" || folder == manifest.id, "{folder} is called {}", manifest.id);
        assert!(!manifest.description.is_empty() && entry.path().join("icon.svg").is_file(), "{folder}");
        count += 1;
    }
    assert!(count >= 2);
}

/// The list and the archives are made by a script.
#[tokio::test(flavor = "multi_thread")]
async fn what_the_script_has_packed_can_be_installed() {
    let code = "import importlib.util, sys\nspec = importlib.util.spec_from_file_location('p', 'scripts/publish_apps.py')\n\
        p = importlib.util.module_from_spec(spec)\nspec.loader.exec_module(p)\nsys.stdout.buffer.write(p.pack(p.APPS / '2048'))";
    let Ok(output) = std::process::Command::new("python3").args(["-c", code]).output() else { return };
    // Windows has a program of this name that only leads to a shop.
    if !output.status.success() && cfg!(windows) {
        return;
    }
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let d = Desk::new(json!({})).await;
    assert_eq!(d.install(output.stdout).await.1["id"], "2048");
}

#[tokio::test(flavor = "multi_thread")]
async fn only_sound_applications_are_installed() {
    let d = Desk::new(json!({})).await;
    for (data, why) in [
        (b"no archive".to_vec(), "不是可以安装的应用"),
        (packed("weather", json!({}), ""), "内置应用"),
        (packed("later", json!({"inkstand": "99.0"}), ""), "99.0"),
        (packed("bad", json!({"network": ["https://x"]}), ""), "network"),
    ] {
        let (status, answer) = d.install(data).await;
        assert_eq!(status, 400);
        assert!(answer["error"].as_str().unwrap().contains(why), "{answer}");
    }
    assert_eq!(order(&d.state().await), "assets weather music calendar clock");
    for operation in ["remove", "settings", "delete_file", "other"] {
        assert_eq!(d.change(json!({"operation": operation, "id": "none", "name": "a"})).await.0, 400, "{operation}");
    }
}
