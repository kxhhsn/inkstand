//! Commands for whoever writes an application: `inkstand app …`. They work
//! without a panel and leave the installed program and its data alone.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use super::manifest::{FILE, file_of};
use super::package::{ICONS, Package};
use crate::app::App;
use crate::audio::Audio;
use crate::http::Http;
use crate::paths::Paths;
use crate::render::Panel;
use crate::util::{Fail, Res, input};

pub const HELP: &str = "\
用法：inkstand app new <文件夹> [屏幕…]         新建一个应用，写明适配哪些屏幕
      inkstand app run <文件夹> [--port 端口]   试运行，修改后自动重新载入
      inkstand app shot <文件夹> <图片.png> [--screen 屏幕] [--storage 文件.json] [步骤…]
                                                画出应用的页面并保存为图片
      inkstand app pack <文件夹> [<文件.zip>]   检查并打包

屏幕是 papers3（不写时的默认值，平板与手机也使用它）或 note4，新建时可以写多个。

步骤按顺序执行，可以是 key:left（方向键、ok、back、menu）、touch:100,200、
swipe:left、wait:500（毫秒）、page:home（首页，应用以卡片显示）和 page:apps。
--storage 给出 app.storage 开始时的内容。";

/// What a new application begins with, beside what belongs to a screen.
const TEMPLATE: [(&str, &[u8]); 3] = [
    ("main.js", include_bytes!("../../apps/template/main.js")),
    (ICONS[0], include_bytes!("../../apps/template/icon.svg")),
    (ICONS[1], include_bytes!("../../apps/template/icon.png")),
];
const MANIFEST: &str = include_str!("../../apps/template/app.json");

fn template(panel: Panel) -> &'static str {
    match panel {
        Panel::Wide => include_str!("../../apps/template/papers3.js"),
        Panel::Note => include_str!("../../apps/template/note4.js"),
    }
}

/// The screen that stands in for a real one of its kind.
fn stand_in(panel: Panel) -> &'static str {
    match panel {
        // Any browser on this computer.
        Panel::Wide => "ip:127.0.0.1",
        Panel::Note => "note4-000000000000",
    }
}

/// Its settings. The first one is the main screen.
fn pretended(panel: Panel) -> Value {
    let id = stand_in(panel);
    match panel {
        Panel::Wide => json!({"id": id, "show": ""}),
        Panel::Note => json!({"id": id, "show": "own", "note4": {"address": "127.0.0.1", "on": false}}),
    }
}

/// The kinds of screens that somebody has named, or the usual one.
pub fn chosen(names: &[&str]) -> Res<Vec<Panel>> {
    let known = Panel::ALL.map(Panel::id).join("、");
    let panel = |name: &&str| {
        Panel::named(name).ok_or_else(|| Fail::Input(format!("没有名为 {name} 的屏幕，可以是 {known}。")))
    };
    if names.is_empty() { Ok(vec![Panel::default()]) } else { names.iter().map(panel).collect() }
}

/// The manifest of the template with only these kinds of screens, each of
/// which has a line of its own there.
fn manifest_for(screens: &[Panel]) -> String {
    let of = |line: &str| {
        Panel::ALL.into_iter().find(|panel| line.trim_start().starts_with(&format!("\"{}\":", panel.id())))
    };
    let kept: Vec<&str> =
        MANIFEST.lines().filter(|line| of(line).is_none_or(|panel| screens.contains(&panel))).collect();
    let last = kept.iter().rposition(|line| of(line).is_some());
    let line = |(i, line): (usize, &&str)| if Some(i) == last { line.trim_end_matches(',') } else { line }.to_string();
    kept.iter().enumerate().map(line).collect::<Vec<_>>().join("\n") + "\n"
}

pub fn create(folder: &Path, screens: &[Panel]) -> Res<()> {
    if folder.exists() && fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_some()) {
        return input(format!("{} 已经存在，而且不是空的。", folder.display()));
    }
    let failed = |e: std::io::Error| Fail::Io(format!("无法写入 {}：{e}", folder.display()));
    fs::create_dir_all(folder).map_err(failed)?;
    fs::write(folder.join(FILE), manifest_for(screens)).map_err(failed)?;
    for (name, data) in TEMPLATE {
        fs::write(folder.join(name), data).map_err(failed)?;
    }
    for panel in Panel::ALL.into_iter().filter(|panel| screens.contains(panel)) {
        fs::write(folder.join(file_of(panel)), template(panel)).map_err(failed)?;
    }
    Ok(())
}

/// Check an application and write it into one file. Returns where that is.
pub fn pack(folder: &Path, file: Option<PathBuf>) -> Res<PathBuf> {
    let package = Package::from_folder(folder)?;
    let name = format!("{}-{}.zip", package.manifest.id, package.manifest.version);
    let file = file.unwrap_or_else(|| PathBuf::from(name));
    fs::write(&file, package.pack()).map_err(|e| Fail::Io(format!("无法写入 {}：{e}", file.display())))?;
    Ok(file)
}

/// A program of its own that shows nothing but this application.
pub fn stage(folder: &Path, data: PathBuf, silent: bool) -> Res<(Arc<App>, String)> {
    let audio = if silent { Audio::silent(1.0) } else { Audio::default() };
    let (app, _) = App::new(Paths::new(Some(data)), Http::default(), audio, false);
    let id = app.core.draft_app(folder)?;
    let kind = format!("app:{id}");
    let home = json!({"home": [{"type": kind}, {"type": "weather"}, {"type": "calendar"}]});
    let boards: Map<String, Value> = Panel::ALL.into_iter().map(|panel| (panel.id().into(), home.clone())).collect();
    app.core.set_config(&json!({"find_remotes": false, "remotes": [], "boards": boards,
        "screens": Panel::ALL.map(pretended), "main_screen": stand_in(Panel::default())}))?;
    Ok((app, id))
}

/// What to draw, and into which file.
pub struct Shot {
    pub folder: PathBuf,
    pub picture: PathBuf,
    pub panel: Panel,
    /// What the application has kept, as JSON.
    pub storage: Option<PathBuf>,
    pub steps: Vec<String>,
}

/// Draw it without a panel, after something was done with it.
pub async fn shot(order: &Shot) -> Res<Vec<String>> {
    let data = std::env::temp_dir().join(format!("inkstand-shot-{}", std::process::id()));
    let drawn = draw(order, data.clone()).await;
    let _ = fs::remove_dir_all(data);
    drawn
}

async fn draw(order: &Shot, data: PathBuf) -> Res<Vec<String>> {
    let Shot { folder, picture, panel, storage, steps } = order;
    if let Some(file) = storage {
        let place = data.join("app-data").join(Package::from_folder(folder)?.manifest.id);
        let copied = fs::create_dir_all(&place).and_then(|()| fs::copy(file, place.join("storage.json")));
        copied.map_err(|e| Fail::Io(format!("无法读取 {}：{e}", file.display())))?;
    }
    let (app, id) = stage(folder, data, true)?;
    let core = app.core.clone();
    let running = tokio::spawn(core.clone().run());
    let _viewer = core.viewer();
    let screen = stand_in(*panel);
    let view = core.view_of(screen);
    core.action(&view, &format!("app:{id}"), false).await?;
    core.show(screen).await;
    for step in steps {
        let (what, value) = step.split_once(':').unwrap_or((step, ""));
        let numbers: Vec<i32> = value.split(',').filter_map(|n| n.trim().parse().ok()).collect();
        match (what, &numbers[..]) {
            ("key", _) => {
                let action = if value == "ok" { "confirm" } else { value };
                core.action(&view, action, false).await?;
            }
            ("touch", &[x, y]) => core.on_touch(&view, (x, y), None).await?,
            ("swipe", _) => {
                let to = match value {
                    "left" => (180, 300),
                    "right" => (780, 300),
                    "up" => (480, 120),
                    "down" => (480, 480),
                    _ => return input(format!("未知步骤：{step}")),
                };
                core.on_touch(&view, (480, 300), Some(to)).await?;
            }
            ("wait", &[ms]) => tokio::time::sleep(Duration::from_millis(ms.max(0) as u64)).await,
            ("page", _) => {
                let action = if value == "home" { "home" } else { "open_apps" };
                core.action(&view, action, false).await?;
            }
            _ => return input(format!("未知步骤：{step}")),
        }
        settle(&core).await;
    }
    settle(&core).await;
    let (name, _) = core.show(screen).await;
    let (_, png) = core.frames.png(&name);
    fs::write(picture, png).map_err(|e| Fail::Io(format!("无法写入 {}：{e}", picture.display())))?;
    let lines = core.apps.lines(&id);
    running.abort();
    core.close().await;
    Ok(lines)
}

/// Wait until nothing has changed for a moment.
async fn settle(core: &crate::core::Core) {
    let (mut versions, begin) = (core.versions(), Instant::now());
    versions.borrow_and_update();
    while begin.elapsed() < Duration::from_secs(2) {
        if tokio::time::timeout(Duration::from_millis(120), versions.changed()).await.is_err() {
            return;
        }
    }
}

/// Show it to somebody who is writing it, until that is ended.
pub async fn run(folder: &Path, port: u16) -> Res<()> {
    // Hidden, so that it does not become a part of the application.
    let (app, id) = stage(folder, folder.join(".inkstand"), false)?;
    let core = app.core.clone();
    core.set_app(core.app().merge(&json!({"lan": false, "port": port, "guide_hidden": true}))?);
    core.apps.echo(true);
    let address = app.server().listen().await.map_err(|e| Fail::Io(format!("无法启动网页服务：{e}")))?;
    tokio::spawn(core.clone().run());
    let fits = |panel: &Panel| core.apps.find(&id).is_some_and(|app| app.manifest.fits(*panel));
    for panel in Panel::ALL.into_iter().filter(fits) {
        core.action(&core.view_of(stand_in(panel)), &format!("app:{id}"), false).await?;
        let screen = if panel == Panel::default() { String::new() } else { format!("#{}", stand_in(panel)) };
        println!("{:<10}http://{address}/screen{screen}", panel.name());
    }
    println!("控制台    http://{address}/");
    println!("键盘的方向键、回车、Esc 和 M 相当于遥控器的按键。修改并保存文件后，应用会自动重新载入。按 Ctrl+C 结束。");
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => break,
            _ = tokio::time::sleep(Duration::from_millis(400)) => {
                core.follow_drafts();
                // Only this computer can reach it, so nobody has to be asked.
                for screen in core.strangers() {
                    core.add_screen(screen["id"].as_str().unwrap_or(""), None)?;
                }
            }
        }
    }
    core.close().await;
    Ok(())
}
