//! Applications that can be installed from the page of this project. The list
//! is written by `scripts/publish_apps.py` from the folder `apps`.

use std::time::Instant;

use parking_lot::Mutex;
use serde_json::{Value, json};
use tokio::sync::Mutex as Turn;

use super::manifest::{Manifest, is_id};
use crate::http::Http;
use crate::releases::{self, File, KEPT, REPOSITORY, newer};
use crate::util::{Fail, Res, clip};

const INDEX: &str = "apps.json";

/// An application in the list.
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub id: String,
    pub name: String,
    pub version: String,
    about: String,
    author: String,
    /// The lowest version of the program that works with it.
    program: String,
    screens: Vec<String>,
    /// Hosts it asks, which the user should know before.
    network: Vec<String>,
    /// As an address of a web page that contains the picture itself.
    icon: String,
    file: File,
}

#[derive(Default)]
pub struct Store {
    known: Mutex<Option<(Instant, Vec<Offer>)>>,
    asking: Turn<()>,
}

fn folder() -> String {
    format!("https://github.com/{REPOSITORY}/releases/download/apps")
}

/// Where the list and its files are now, if they have moved to another server.
/// Every version of this program that is in use follows them.
fn moved(index: &Value) -> Option<String> {
    let place = index["moved_to"].as_str()?.trim_end_matches('/');
    let host = place.strip_prefix("https://")?.split('/').next()?;
    let plain = place.len() <= 200 && place.bytes().all(|b| b.is_ascii_graphic()) && !place.contains(['?', '#', '@']);
    (plain && host.contains('.')).then(|| place.to_string())
}

fn read(index: &Value, folder: &str) -> Vec<Offer> {
    let offer = |row: &Value| {
        let text = |name: &str, limit: usize| clip(row[name].as_str().unwrap_or(""), limit).to_string();
        let texts = |name: &str| -> Vec<String> {
            row[name].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_string)).collect()
        };
        let icon = row["icon"].as_str().unwrap_or("");
        let drawn = icon.starts_with("data:image/") && icon.len() < 100_000;
        let offer = Offer {
            file: releases::listed(row, folder, ".zip")?,
            id: text("id", 32),
            name: text("name", 16),
            version: text("version", 24),
            about: text("description", 80),
            author: text("author", 40),
            program: text("inkstand", 24),
            screens: texts("screens"),
            network: texts("network"),
            icon: if drawn { icon.into() } else { String::new() },
        };
        (is_id(&offer.id) && !offer.name.is_empty() && !offer.version.is_empty()).then_some(offer)
    };
    index["apps"].as_array().into_iter().flatten().filter_map(offer).collect()
}

impl Offer {
    /// The row for the page. `present` is the version that is installed.
    pub fn row(&self, present: Option<&Manifest>) -> Value {
        let needs = newer(&self.program, env!("CARGO_PKG_VERSION")).then_some(&self.program);
        json!({"id": self.id, "name": self.name, "version": self.version, "about": self.about, "author": self.author,
            "screens": self.screens, "network": self.network, "icon": self.icon, "size": self.file.size, "needs": needs,
            "installed": present.map(|m| &m.version),
            "newer": present.is_some_and(|m| newer(&self.version, &m.version))})
    }
}

impl Store {
    pub async fn list(&self, http: &Http, mirror: &str, again: bool) -> Res<Vec<Offer>> {
        let _turn = self.asking.lock().await;
        if let Some((at, list)) = &*self.known.lock()
            && !again
            && at.elapsed() < KEPT
        {
            return Ok(list.clone());
        }
        let mut place = folder();
        let mut index = releases::index(http, mirror, &format!("{place}/{INDEX}")).await?;
        if let Some(new) = moved(&index) {
            // The mirror only knows GitHub.
            let answer = releases::index(http, "", &format!("{new}/{INDEX}")).await;
            index = answer.map_err(|_| Fail::Service("无法连接应用商店，请检查网络或系统代理。".into()))?;
            place = new;
        }
        let list = read(&index, &place);
        *self.known.lock() = Some((Instant::now(), list.clone()));
        Ok(list)
    }

    /// Fetch one of them.
    pub async fn fetch(&self, http: &Http, mirror: &str, id: &str) -> Res<Vec<u8>> {
        let list = self.list(http, mirror, false).await?;
        let offer = list.iter().find(|offer| offer.id == id);
        let offer = offer.ok_or_else(|| Fail::Input("列表中没有这个应用，请刷新后重试。".into()))?;
        releases::download(http, mirror, &offer.file, |_| {}).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_complete_offers_are_shown() {
        let good = json!({"id": "a-b", "name": "甲", "version": "1.2", "file": "a-b-1.2.zip", "size": 9,
            "sha256": "AB".repeat(32), "icon": "data:image/png;base64,AA==", "inkstand": "99.0", "screens": ["papers3"]});
        let read = |index: &Value| read(index, &folder());
        let list = read(&json!({"apps": [good]}));
        assert_eq!(list[0].file.url, "https://github.com/kxhhsn/inkstand/releases/download/apps/a-b-1.2.zip");
        let old = Manifest { version: "1.1".into(), ..Default::default() };
        let row = list[0].row(Some(&old));
        assert_eq!((&row["needs"], &row["newer"], &row["installed"]), (&json!("99.0"), &json!(true), &json!("1.1")));
        assert_eq!(list[0].row(None)["newer"], false);
        for (field, value) in [
            ("id", json!("../x")),
            ("name", json!("")),
            ("file", json!("../v1/a.zip")),
            ("file", json!("a.exe")),
            ("sha256", json!("ab")),
        ] {
            let mut bad = good.clone();
            bad[field] = value;
            assert_eq!(read(&json!({"apps": [bad]})), [], "{field}");
        }
        let mut other = good.clone();
        other["icon"] = json!("https://elsewhere.example/a.png");
        assert_eq!(read(&json!({"apps": [other]}))[0].icon, "");
        assert_eq!(read(&Value::Null), []);
    }

    #[test]
    fn the_list_may_move_to_another_server() {
        let to = |place: &str| moved(&json!({"apps": [], "moved_to": place}));
        assert_eq!(to("https://apps.example.com/inkstand/").as_deref(), Some("https://apps.example.com/inkstand"));
        for bad in
            ["http://apps.example.com", "https://localhost", "https://me@example.com", "https://a.example/?x", ""]
        {
            assert_eq!(to(bad), None, "{bad}");
        }
        assert_eq!(moved(&json!({"apps": []})), None);
    }
}
