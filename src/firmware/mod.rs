//! Getting the firmware onto a screen: from GitHub or a file, over USB or
//! over the network.

mod device;
mod image;
pub mod published;
mod setup;
mod wireless;

use std::sync::Arc;
use std::time::{Duration, Instant};

use log::{info, warn};
use parking_lot::Mutex;
use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::Mutex as Turn;
use tokio::task::spawn_blocking;

pub use device::{Device, Step, flash, list};
pub use image::{Board, Image};
pub use published::Published;
pub use setup::Info;

use crate::http::Http;
use crate::releases::{self, KEPT};
use crate::util::{Fail, Res, input, service};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    #[default]
    Idle,
    Downloading,
    Connecting,
    Writing,
    Restarting,
    Done,
    Failed,
}

impl Phase {
    fn is_running(self) -> bool {
        !matches!(self, Self::Idle | Self::Done | Self::Failed)
    }
}

/// Progress of the current or last installation.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Job {
    pub phase: Phase,
    pub percent: u8,
    pub message: String,
    pub version: String,
    /// The screen that gets it over the network; empty for the one on the
    /// cable.
    pub screen: String,
    /// What the new firmware said after its first start.
    pub device: Option<Info>,
}

pub struct Firmware {
    http: Arc<Http>,
    job: Mutex<Job>,
    /// A file the user picked instead of a published version.
    file: Mutex<Option<Arc<Image>>>,
    /// The published versions, once somebody has asked for them.
    known: Mutex<Option<(Instant, Vec<Published>)>>,
    asking: Turn<()>,
    /// Only one program may use the cable at a time.
    cable: Turn<()>,
    /// What a screen is about to fetch.
    offer: Mutex<Option<wireless::Offer>>,
    changed: Box<dyn Fn() + Send + Sync>,
}

impl Firmware {
    pub fn new(http: Arc<Http>, changed: Box<dyn Fn() + Send + Sync>) -> Arc<Self> {
        Arc::new(Self {
            http,
            job: Mutex::default(),
            file: Mutex::default(),
            known: Mutex::default(),
            asking: Turn::default(),
            cable: Turn::default(),
            offer: Mutex::default(),
            changed,
        })
    }

    pub fn job(&self) -> Job {
        self.job.lock().clone()
    }

    pub fn file(&self) -> Value {
        match &*self.file.lock() {
            Some(image) => json!({"size": image.size(), "version": image.version, "board": image.board}),
            None => Value::Null,
        }
    }

    /// Keep a file for the next installation.
    pub fn accept(&self, data: Vec<u8>) -> Res<Value> {
        let image = Image::parse(data)?;
        *self.file.lock() = Some(Arc::new(image));
        Ok(self.file())
    }

    /// The published versions, newest first.
    pub async fn versions(&self, mirror: &str, refresh: bool) -> Res<Vec<Published>> {
        let _turn = self.asking.lock().await;
        if let Some((at, list)) = &*self.known.lock()
            && !refresh
            && at.elapsed() < KEPT
        {
            return Ok(list.clone());
        }
        let list = published::list(&self.http, mirror, Board::PaperS3).await?;
        // The index is away for a moment while a new one takes its place.
        if !list.is_empty() {
            self.remember(list.clone());
        }
        Ok(list)
    }

    pub fn remember(&self, list: Vec<Published>) {
        *self.known.lock() = Some((Instant::now(), list));
        (self.changed)();
    }

    /// What these screens, given with their firmware, can be updated to. Null
    /// as long as nobody has asked for the published versions.
    pub fn updates(&self, screens: Vec<(String, String)>) -> Value {
        let known = self.known.lock();
        let Some((_, list)) = &*known else { return Value::Null };
        let row = |(id, firmware): (String, String)| {
            let newer = published::update(list, &firmware)?;
            let wireless = newer.signature.is_some();
            Some((id, json!({"version": newer.version, "needs": newer.needs(), "wireless": wireless})))
        };
        Value::Object(screens.into_iter().filter_map(row).collect())
    }

    fn update(&self, change: impl FnOnce(&mut Job)) {
        let changed = {
            let mut job = self.job.lock();
            let before = job.clone();
            change(&mut job);
            *job != before
        };
        if changed {
            (self.changed)();
        }
    }

    /// Install a published version or the accepted file in the background.
    pub fn install(self: &Arc<Self>, mirror: String, data: &Value) -> Res<()> {
        let port = data["port"].as_str().unwrap_or("").to_string();
        let known = list().into_iter().find(|d| d.port == port);
        // A pretended device for tests has a terminal instead of a USB port.
        let testing = cfg!(debug_assertions) && port.starts_with("/dev/pts/");
        let board = match known {
            None if !testing => return input("没有找到这个设备，请检查 USB 连接。"),
            None => Board::ALL.into_iter().find(|b| data["board"] == b.id()).unwrap_or(Board::PaperS3),
            Some(device) if device.denied => return input("没有权限访问这个 USB 设备，请先点“授权”。"),
            Some(device) => device.board,
        };
        let version = data["version"].as_str().unwrap_or("").to_string();
        let file = self.file.lock().clone();
        if version.is_empty() && file.is_none() {
            return input("请选择要刷写的固件版本或文件。");
        }
        if version.is_empty()
            && let Some(image) = &file
            && image.board != board
        {
            return input(format!("这个固件是给 {} 的，接上的是 {}。", image.board.name(), board.name()));
        }
        let forget = data["forget_settings"] == true;
        let phase = if version.is_empty() { Phase::Connecting } else { Phase::Downloading };
        self.begin(Job { phase, version: version.clone(), ..Default::default() })?;
        let me = self.clone();
        tokio::spawn(async move {
            let result = me.run(&mirror, version, file, port, board, forget).await;
            me.update(|job| match result {
                Ok((restarted, device)) => {
                    (job.phase, job.percent, job.device) = (Phase::Done, 100, device);
                    job.message = if restarted {
                        "固件已写入，设备已重新启动。"
                    } else {
                        "固件已写入。请按一下侧边电源键，让设备重新启动。"
                    }
                    .into();
                }
                Err(e) => (job.phase, job.message) = (Phase::Failed, e.to_string()),
            });
        });
        Ok(())
    }

    async fn run(
        self: &Arc<Self>, mirror: &str, version: String, file: Option<Arc<Image>>, port: String, board: Board,
        forget: bool,
    ) -> Res<(bool, Option<Info>)> {
        let image = if version.is_empty() {
            file.ok_or_else(|| Fail::Input("请先选择固件文件。".into()))?
        } else {
            Arc::new(self.fetch(mirror, &version).await?.0)
        };
        if image.board != board {
            return service(format!("下载的文件不是 {} 的固件，没有刷写。", board.name()));
        }
        let _cable = self.cable.lock().await;
        self.update(|job| {
            if let Some(version) = &image.version {
                job.version = version.clone();
            }
        });
        let me = self.clone();
        let target = port.clone();
        let written = spawn_blocking(move || {
            flash(&target, &image, forget, &mut |step| {
                me.update(|job| match step {
                    Step::Connecting => (job.phase, job.percent) = (Phase::Connecting, 0),
                    Step::Writing(share) => (job.phase, job.percent) = (Phase::Writing, (share * 100.0) as u8),
                    Step::Restarting => (job.phase, job.percent) = (Phase::Restarting, 100),
                });
            })
        })
        .await
        .unwrap_or_else(|_| service("刷写程序意外中断，请重新进入下载模式再试一次。"));
        let restarted = written.inspect_err(|e| warn!("刷写固件失败：{e}"))?;
        info!("固件已写入 {port}");
        // The device disappears for a moment while it restarts.
        let until = Instant::now() + Duration::from_secs(15);
        while Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(1200)).await;
            // It may come back under another name.
            let mut present = list();
            present.retain(|d| d.board == board && !d.denied);
            let same = present.iter().any(|d| d.port == port) || port.starts_with("/dev/pts/");
            let port = if same { Some(port.clone()) } else { present.into_iter().next().map(|d| d.port) };
            let Some(port) = port else { continue };
            let answer = spawn_blocking(move || setup::info(&port)).await;
            if let Ok(Ok(Some(info))) = answer {
                return Ok((true, Some(info)));
            }
        }
        Ok((restarted, None))
    }

    /// A published version and its signature, if it has one.
    async fn fetch(&self, mirror: &str, version: &str) -> Res<(Image, Option<Vec<u8>>)> {
        let list = self.versions(mirror, false).await?;
        let wanted = list.iter().find(|p| p.version == version);
        let wanted = wanted.ok_or_else(|| Fail::Service("没有找到这个版本的固件，请重新获取版本列表。".into()))?;
        if let Some(program) = wanted.needs() {
            return input(format!("固件 {version} 需要砚屏 {program} 或更高版本，请先更新软件。"));
        }
        let data = releases::download(&self.http, mirror, &wanted.file, |share| {
            self.update(|job| job.percent = (share.min(1.0) * 100.0) as u8);
        });
        Ok((Image::parse(data.await?)?, wanted.signature.clone()))
    }

    /// Wi-Fi settings of a connected device.
    pub async fn wifi(&self, data: &Value) -> Res<Value> {
        let text = |name: &str| data[name].as_str().unwrap_or("").to_string();
        let Ok(_cable) = self.cable.try_lock() else { return input("设备正在使用，请稍后再试。") };
        let (port, operation) = (text("port"), text("operation"));
        let (ssid, password, server) = (text("ssid"), text("password"), text("server"));
        let work = move || {
            Ok(match operation.as_str() {
                "info" => json!({"device": setup::info(&port)?}),
                "scan" => json!({"networks": setup::scan(&port)?}),
                "save" => json!({"id": setup::save(&port, &ssid, &password, &server)?}),
                _ => return input("Wi-Fi 设置请求无效。"),
            })
        };
        spawn_blocking(work).await.unwrap_or_else(|_| service("读取设备失败，请重新连接后再试。"))
    }
}
