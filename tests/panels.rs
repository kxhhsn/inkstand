//! Every kind of screens has to be complete: the five applications that belong
//! to this program, a start page that can be arranged, a part of the template,
//! and its place in the documents. Whoever adds one finds here what is missing.

mod common;

use std::path::Path;

use common::Bench;
use inkstand::apps::manifest::file_of;
use inkstand::apps::package::Package;
use inkstand::apps::{BUILT_IN, develop};
use inkstand::render::Panel;
use serde_json::{Value, json};

/// The settings of a screen of this kind, which is not really there.
fn screen(panel: Panel) -> Value {
    match panel {
        Panel::Wide => json!({"id": "e8f60a85aa01", "show": "own"}),
        Panel::Note => {
            json!({"id": "note4-0a1b2c3d4e5f", "show": "own", "note4": {"address": "127.0.0.1", "on": false}})
        }
    }
}

async fn preview(b: &Bench, query: String) -> image::GrayImage {
    let png = b.request("GET", &format!("/api/preview.png?{query}"), Value::Null, "127.0.0.1", &[]).await.2;
    image::load_from_memory(&png).unwrap().to_luma8()
}

#[tokio::test]
async fn every_kind_has_the_five_applications_and_a_start_page() {
    for panel in Panel::ALL {
        let screen = screen(panel);
        let id = screen["id"].as_str().unwrap().to_string();
        let b = Bench::new(json!({"screens": [screen]})).await;
        let mut seen = vec![preview(&b, format!("home={}", panel.id())).await];
        for app in &BUILT_IN {
            let action = json!({"action": format!("open_{}", app.id), "screen": id});
            assert_eq!(b.api("POST", "/api/action", action).await.0, 200, "{} on {}", app.id, panel.name());
            seen.push(preview(&b, format!("screen={id}")).await);
        }
        for (i, picture) in seen.iter().enumerate() {
            let (w, h) = panel.size();
            assert_eq!(picture.dimensions(), (w as u32, h as u32), "{}", panel.name());
            assert!(!seen[..i].contains(picture), "two pages of {} look the same", panel.name());
        }
        // The control page learns from this what there is to arrange.
        let panels = b.api("GET", "/api/state", Value::Null).await.1["panels"].clone();
        let own = panels.as_array().unwrap().iter().find(|row| row["id"] == panel.id()).unwrap();
        assert_eq!((own["places"].as_array().unwrap().len(), &own["name"]), (3, &json!(panel.name())));
    }
}

/// The charge stands beside the time. One of another kind of screens would
/// mislead whoever arranges the cards.
#[tokio::test]
async fn a_start_page_shows_the_charge_of_a_screen_of_its_kind() {
    let main = json!({"id": "e8f60a85aa01", "show": ""});
    let b = Bench::new(json!({"screens": [main, screen(Panel::Note)]})).await;
    // Without the time, which may go on meanwhile.
    let corner = async |panel: Panel| {
        let picture = preview(&b, format!("home={}", panel.id())).await;
        let (from, height) = (picture.width() * 13 / 20, picture.height() / 9);
        image::imageops::crop_imm(&picture, from, 0, picture.width() - from, height).to_image()
    };
    let before = (corner(Panel::Wide).await, corner(Panel::Note).await);
    let about = [("x-paper-id", "e8f60a85aa01"), ("x-paper-model", "PaperS3"), ("x-paper-battery", "40")];
    let asked = b.request("GET", "/api/picture?after=-1", Value::Null, "192.168.1.50", &about).await;
    assert_eq!(asked.0, 200);
    assert!(corner(Panel::Wide).await != before.0, "the PaperS3 has told its charge");
    assert!(corner(Panel::Note).await == before.1, "which is nothing for the NOTE4");
}

/// `inkstand app new` with every choice of screens makes something that can be
/// packed at once.
#[test]
fn a_new_application_is_made_for_the_chosen_screens() {
    for mask in 1..1usize << Panel::ALL.len() {
        let chosen: Vec<Panel> = (0..Panel::ALL.len()).filter(|i| mask >> i & 1 == 1).map(|i| Panel::ALL[i]).collect();
        let folder = tempfile::tempdir().unwrap();
        let place = folder.path().join("new");
        develop::create(&place, &chosen).unwrap();
        let made = Package::from_folder(&place).unwrap();
        for panel in Panel::ALL {
            assert_eq!(made.manifest.fits(panel), chosen.contains(&panel), "{chosen:?}: {}", panel.name());
        }
        assert_eq!(Package::read(&made.pack()).unwrap().manifest, made.manifest);
        assert!(develop::create(&place, &chosen).is_err(), "nothing is overwritten");
    }
    assert_eq!(develop::chosen(&[]).unwrap(), [Panel::default()]);
    assert!(develop::chosen(&["paper9"]).is_err());
}

#[test]
fn every_kind_is_in_the_template_and_in_the_documents() {
    let read = |name: &str| std::fs::read_to_string(name).unwrap();
    let template = Package::from_folder(Path::new("apps/template")).unwrap().manifest;
    for panel in Panel::ALL {
        let (id, name, (w, h)) = (panel.id(), panel.name(), panel.size());
        assert!(template.fits(panel), "apps/template has no {}", file_of(panel));
        let guide = read("docs/apps.md");
        // A chapter of its own: what it can show, how it is used, what suits it.
        assert!(guide.contains(&format!("### {name}（`{id}`）")), "docs/apps.md says nothing about {name}");
        assert!(guide.contains(&format!("{w}×{h}")), "docs/apps.md does not tell the size of {name}");
        let page = read("web/screens.js");
        assert!(page.contains(&format!("{id}: ['{name}'")), "web/screens.js does not tell how to add {name}");
        for document in ["README.md", "README.en.md", "docs/controls.md", "docs/architecture.md"] {
            assert!(read(document).contains(name), "{document} says nothing about {name}");
        }
    }
}
