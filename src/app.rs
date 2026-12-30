//! The running application: dashboard, web service and desktop integration.

use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::audio::Audio;
use crate::config::screen_id;
use crate::container;
use crate::core::Core;
use crate::desktop::{self, Request, entry};
use crate::firmware::Firmware;
use crate::http::Http;
use crate::localtime;
use crate::note4;
use crate::papers3;
use crate::paths::Paths;
use crate::releases;
use crate::server::Server;
use crate::server::login::Login;
use crate::settings::AppSettings;
use crate::update::Update;
use crate::util::{Res, input, service};

pub struct App {
    pub core: Arc<Core>,
    pub firmware: Arc<Firmware>,
    pub update: Arc<Update>,
    pub login: Login,
    server: OnceLock<Server>,
    requests: UnboundedSender<Request>,
    /// Somebody wants the program to start again after its end.
    again: AtomicBool,
}

impl App {
    /// The application and what the user asks of the desktop. With `server`
    /// there is no desktop, and the page is made for other devices.
    pub fn new(paths: Paths, http: Http, audio: Audio, server: bool) -> (Arc<Self>, UnboundedReceiver<Request>) {
        let settings = AppSettings::load(&paths, server);
        let login = Login::new(paths.login());
        localtime::choose(&settings.time_zone);
        let core = Core::new(paths, http, settings, audio);
        let changed = || {
            let core = Arc::downgrade(&core);
            Box::new(move || {
                if let Some(core) = core.upgrade() {
                    core.touch();
                }
            })
        };
        let firmware = Firmware::new(core.http.clone(), changed());
        let (requests, wanted) = unbounded_channel();
        let update = Update::new(core.http.clone(), core.paths.clone(), changed(), requests.clone());
        let again = AtomicBool::new(false);
        let app = Arc::new(Self { core, firmware, update, login, server: OnceLock::new(), requests, again });
        let _ = app.server.set(Server::new(app.clone()));
        (app, wanted)
    }

    pub fn server(&self) -> &Server {
        self.server.get().expect("set when created")
    }

    pub fn requests(&self) -> UnboundedSender<Request> {
        self.requests.clone()
    }

    /// Whether the program takes its own place when it ends, as a newer
    /// version or because nobody else would start it again.
    pub fn starts_again(&self) -> bool {
        self.update.is_installed() || self.again.load(Ordering::Relaxed)
    }

    /// The control page as seen from this computer.
    pub fn address(&self) -> String {
        format!("http://127.0.0.1:{}/", self.server().address().map_or(0, |a| a.port()))
    }

    /// State that is not part of the dashboard itself.
    pub fn live_parts(&self) -> Vec<(&'static str, Value)> {
        vec![
            ("firmware", json!(self.firmware.job())),
            ("firmware_updates", self.firmware.updates(self.core.firmwares())),
            ("update", json!(self.update.job())),
        ]
    }

    /// Facts for the settings page that are expensive or rarely needed.
    pub async fn info(&self) -> Value {
        let speakers = self.core.audio.speakers().await;
        let settings = self.core.app();
        let [offset, system_offset] = localtime::offsets();
        json!({
            "version": env!("CARGO_PKG_VERSION"),
            "system": std::env::consts::OS,
            "port": self.port(),
            "addresses": self.lan_address().into_iter().collect::<Vec<_>>(),
            "cut_off": container::is_cut_off(),
            "repository": releases::REPOSITORY,
            "mirror": releases::MIRROR,
            "upgrades": releases::Installed::here().replaces_itself(),
            "speakers": speakers.unwrap_or_default(),
            "chinese_font": self.core.frames.has_chinese(),
            "data": self.core.paths.data,
            "desktop": desktop::status(&self.remote_addresses(), settings.server),
            "password": self.login.is_set(),
            "system_zone": localtime::system(),
            "system_offset": system_offset,
            "offset": offset,
            "time": localtime::now().strftime("%Y-%m-%d %H:%M").to_string(),
            "settings": settings,
        })
    }

    fn port(&self) -> u16 {
        self.server().address().map_or(self.core.app().port, |a| a.port())
    }

    /// The control page as seen from other devices.
    pub fn lan_address(&self) -> Option<String> {
        lan_address().map(|ip| format!("http://{}", SocketAddr::new(ip, self.port())))
    }

    /// Screens in the network, whether they are used here or not, or the one
    /// at an address.
    pub async fn find_screens(&self, address: &str) -> Res<Vec<Value>> {
        if address.is_empty() && container::is_cut_off() {
            return service(container::ADVICE);
        }
        let (notes, papers) = if address.is_empty() {
            let Some(IpAddr::V4(own)) = lan_address() else {
                return service("未检测到局域网，请检查网络连接。");
            };
            tokio::join!(note4::find(own, true), papers3::find(own))
        } else {
            let (Some(note), Some(paper)) = (note4::address(address), papers3::address(address)) else {
                return input("请填写局域网中的 IPv4 地址，例如 192.168.1.20。");
            };
            let (note, paper) = tokio::join!(note4::look(note), papers3::look(paper));
            (note.into_iter().collect(), paper.into_iter().collect())
        };
        let config = self.core.config();
        let mut found = self.core.strangers();
        // One that was removed has forgotten this computer. What it answers now counts.
        found.retain(|row| row["refused"] == false || !papers.iter().any(|paper| row["id"] == paper.id));
        found.iter_mut().for_each(|row| row["state"] = json!("waiting"));
        for note in notes {
            found.push(json!({"id": note.id, "kind": "note4", "address": note.address, "state": note.state}));
        }
        for paper in papers {
            if !found.iter().any(|row| row["id"] == paper.id) {
                let state = if paper.free { "free" } else { "taken" };
                found.push(json!({"id": paper.id, "kind": "papers3", "address": paper.address, "state": state,
                    "firmware": paper.firmware, "battery": paper.battery}));
            }
        }
        if found.is_empty() && !address.is_empty() {
            return service("该地址没有屏幕响应。请确认设备已唤醒，并与本机处于同一局域网。");
        }
        for row in &mut found {
            row["added"] = json!(config.screen(row["id"].as_str().unwrap_or("")).is_some());
        }
        Ok(found)
    }

    /// Speak to the screens in the network until this one is there. It has
    /// just been told on the cable where this computer is. If both are in the
    /// Wi-Fi, some routers do not pass on its question for the way, but it
    /// learns the way from whoever speaks to it.
    pub fn expect(&self, id: &str) {
        let (core, id) = (self.core.clone(), id.to_string());
        tokio::spawn(async move {
            for _ in 0..6 {
                tokio::time::sleep(Duration::from_secs(5)).await;
                match lan_address() {
                    Some(IpAddr::V4(own)) if !core.is_online(&id) => papers3::find(own).await,
                    _ => return,
                };
            }
        });
    }

    /// Use a screen that was found or that asks for it.
    pub async fn add_screen(&self, data: &Value) -> Res<()> {
        let text = |name: &str| data[name].as_str().unwrap_or("").trim();
        let (id, address) = (text("id"), text("address"));
        if !screen_id(id) {
            return input("屏幕设置无效。");
        }
        if text("kind") == "note4" {
            return self.core.add_screen(id, Some(address));
        }
        // All others come to this computer, so there has to be a way in.
        if !self.core.app().lan {
            self.change(&json!({"lan": true})).await?;
        }
        let stranger = self.core.strangers().into_iter().find(|row| row["id"] == id);
        // One that asks for pictures only has to be let in. After it was
        // removed it does not ask any more, unless its firmware is an old one.
        let asks = stranger.as_ref().is_some_and(|row| row["refused"] == false || row["kind"] == "browser");
        if !asks {
            if container::is_cut_off() {
                return service(container::ADVICE);
            }
            let told = match papers3::address(address) {
                Some(place) => papers3::adopt(place, id, self.port(), &self.core.app().id).await,
                None => input("屏幕的地址无效，请重新搜索。"),
            };
            if stranger.is_none() {
                told?;
            }
        }
        self.core.add_screen(id, None)
    }

    fn remote_addresses(&self) -> Vec<String> {
        self.core.config().remotes.iter().map(|r| r.address.clone()).collect()
    }

    pub async fn change(&self, data: &Value) -> Res<Value> {
        let settings = self.core.app().merge(data)?;
        settings.save(&self.core.paths)?;
        localtime::choose(&settings.time_zone);
        self.core.set_app(settings);
        if self.server().listen().await.is_err() {
            return service("设置已保存，但网页服务没能切换到新的端口。");
        }
        Ok(self.info().await)
    }

    /// Something only a person at this computer may ask for, or who has the
    /// password of one without a desktop.
    pub async fn act(&self, data: &Value) -> Res<()> {
        let on = data["on"] == true;
        let action = data["action"].as_str().unwrap_or("");
        if self.core.app().server {
            // The service manager starts the program again at once, and gives
            // it access to the devices that are used by then.
            if !matches!(action, "restart" | "authorize") {
                return input("未知操作。");
            }
            if self.core.app().container {
                // Whether anything starts a container again is up to the user.
                self.again.store(true, Ordering::Relaxed);
            } else if !desktop::is_service() {
                return service("程序不是作为系统服务运行的，请在主机上手动重新启动。");
            }
            let _ = self.requests.send(Request::Quit);
            return Ok(());
        }
        let request = match action {
            "open" => Request::Open(data["token"].as_str().map(String::from)),
            "browse" => Request::Browse,
            "quit" => Request::Quit,
            "autostart" => {
                entry::set_autostart(on)?;
                Request::Autostart(on)
            }
            #[cfg(target_os = "linux")]
            "add_to_menu" => return entry::add_to_menu(),
            #[cfg(target_os = "linux")]
            "authorize" => {
                desktop::access::request(&self.remote_addresses()).await?;
                self.core.restart_remotes();
                return Ok(());
            }
            // Both permissions that macOS wants for a remote. The threads
            // that serve it notice by themselves.
            #[cfg(target_os = "macos")]
            "authorize" => return crate::remote::macos::request().await,
            // Whether the keys of a remote come to this program only, or
            // Windows takes it for a keyboard.
            #[cfg(windows)]
            "authorize" | "release" => {
                let remotes = match data["address"].as_str() {
                    Some(address) => vec![address.to_string()],
                    None => self.remote_addresses(),
                };
                return crate::remote::driver::request(&remotes, action == "authorize").await;
            }
            _ => return input("未知操作。"),
        };
        let _ = self.requests.send(request);
        Ok(())
    }
}

/// The address other devices reach this computer at.
pub fn lan_address() -> Option<IpAddr> {
    // Connecting a UDP socket sends nothing; it only selects the interface.
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("223.5.5.5:53").ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then_some(ip)
}
