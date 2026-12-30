//! The published versions of the firmware. They have numbers of their own and
//! are released apart from the program, on a page of GitHub that always has
//! the same address.

use serde_json::{Value, json};

use super::Board;
use crate::http::Http;
use crate::releases::{self, File, REPOSITORY, newer};
use crate::util::{Res, clip};

/// Names all versions and their checksums. It is written by
/// `scripts/publish_firmware.py`.
const INDEX: &str = "firmware.json";

#[derive(Clone, Debug, PartialEq)]
pub struct Published {
    pub version: String,
    pub date: String,
    pub notes: String,
    /// The lowest version of the program that works with it.
    pub program: String,
    /// Shows a screen that its program comes from the publisher. Without it
    /// the version can only be installed over USB.
    pub signature: Option<Vec<u8>>,
    pub file: File,
}

impl Published {
    /// The version of the program that is needed first if this one is too old.
    pub fn needs(&self) -> Option<&str> {
        newer(&self.program, env!("CARGO_PKG_VERSION")).then_some(&self.program)
    }

    /// The row of a version for the page.
    pub fn row(&self) -> Value {
        json!({"version": self.version, "date": self.date, "notes": self.notes, "needs": self.needs()})
    }
}

/// What a screen with this firmware can be updated to. A version that needs
/// another program is only named if there is nothing else.
pub fn update<'a>(list: &'a [Published], firmware: &str) -> Option<&'a Published> {
    let later = || list.iter().filter(|p| newer(&p.version, firmware));
    later().find(|p| p.needs().is_none()).or_else(|| later().next())
}

/// Where the files for a board are.
fn page(board: Board) -> String {
    format!("https://github.com/{REPOSITORY}/releases/download/{}-firmware", board.id())
}

/// All versions for a board, the newest first.
pub async fn list(http: &Http, mirror: &str, board: Board) -> Res<Vec<Published>> {
    Ok(read(&releases::index(http, mirror, &format!("{}/{INDEX}", page(board))).await?, board))
}

fn read(index: &Value, board: Board) -> Vec<Published> {
    let plain = |text: &str| text.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_+.".contains(&b));
    let version = |row: &Value| {
        let text = |name: &str| row[name].as_str().unwrap_or("").to_string();
        let version = text("version");
        let numbered = version.starts_with(|c: char| c.is_ascii_digit()) && version.len() <= 24 && plain(&version);
        Some(Published {
            file: releases::listed(row, &page(board), ".bin").filter(|_| numbered)?,
            version,
            date: clip(&text("date"), 10).to_string(),
            notes: clip(&text("notes"), 4000).to_string(),
            program: text("program"),
            signature: super::wireless::signature(&text("signature")),
        })
    };
    let mut list: Vec<Published> = index["versions"].as_array().into_iter().flatten().filter_map(version).collect();
    list.sort_by_key(|p| std::cmp::Reverse(crate::releases::number(&p.version)));
    list
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// An index as it is published, with these versions and what they need.
    pub fn sample(versions: &[(&str, &str)]) -> Vec<Published> {
        let row = |(version, program): &(&str, &str)| {
            json!({"version": version, "date": "2026-12-26", "program": program, "size": 5, "sha256": "AB".repeat(32),
                "file": format!("inkstand-firmware-papers3-{version}.bin"), "notes": "新内容"})
        };
        read(&json!({"versions": versions.iter().map(row).collect::<Vec<_>>()}), Board::PaperS3)
    }

    #[test]
    fn the_index_names_all_versions() {
        let list = sample(&[("1.0", "1.0.0"), ("2.10", "1.1.0"), ("2.9", "1.1.0")]);
        assert_eq!(list.iter().map(|p| p.version.as_str()).collect::<Vec<_>>(), ["2.10", "2.9", "1.0"]);
        let file = &list[2].file;
        let folder = "https://github.com/kxhhsn/inkstand/releases/download/papers3-firmware";
        assert_eq!(file.url, format!("{folder}/inkstand-firmware-papers3-1.0.bin"));
        assert_eq!((file.sha256.as_str(), file.size), ("ab".repeat(32).as_str(), 5));
        // What is incomplete or leads elsewhere does not count.
        let good = json!({"version": "2.0", "file": "a.bin", "sha256": "ab".repeat(32)});
        assert_eq!(read(&json!({"versions": [good]}), Board::PaperS3).len(), 1);
        for (field, value) in [
            ("version", json!("")),
            ("version", json!("v2.0")),
            ("version", json!("2.0<b>")),
            ("file", json!("../v1.0.1/a.bin")),
            ("file", json!("a.exe")),
            ("sha256", json!("ab")),
            ("sha256", Value::Null),
        ] {
            let mut bad = good.clone();
            bad[field] = value;
            assert_eq!(read(&json!({"versions": [bad]}), Board::PaperS3), [], "{field}");
        }
        assert_eq!(read(&json!("<!DOCTYPE html>"), Board::PaperS3), []);
    }

    #[test]
    fn a_screen_is_offered_what_works_with_this_program() {
        let offer = |versions: &[(&str, &str)], firmware: &str| {
            let list = sample(versions);
            update(&list, firmware).map(|p| (p.version.clone(), p.needs().map(str::to_string)))
        };
        let usual = [("2.0", "1.0.0"), ("1.1", "1.0.0"), ("1.0", "1.0.0")];
        assert_eq!(offer(&usual, "1.0"), Some(("2.0".into(), None)));
        assert_eq!((offer(&usual, "2.0"), offer(&usual, "2.0.1"), offer(&[], "1.0")), (None, None, None));
        let later = [("3.0", "99.0.0"), ("2.0", "1.0.0")];
        assert_eq!(offer(&later, "1.0"), Some(("2.0".into(), None)));
        assert_eq!(offer(&later, "2.0"), Some(("3.0".into(), Some("99.0.0".into()))));
    }
}
