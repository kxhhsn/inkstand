//! Compares how data is read with recorded answers.

use inkstand::music::library;
use inkstand::quotes::{self, History};
use inkstand::render::scene::Point;
use inkstand::urls;
use serde_json::{Value, json};

fn fixture(name: &str) -> Value {
    let path = format!("{}/tests/fixtures/{name}.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

/// Collects differences so that one run shows all of them.
#[derive(Default)]
struct Diff(Vec<String>);

impl Diff {
    fn check(&mut self, what: &str, input: &Value, expected: &Value, got: Value) {
        // 1 and 1.0 are the same number.
        let same_number = expected.is_number() && expected.as_f64() == got.as_f64();
        if *expected != got && !same_number {
            self.0.push(format!("{what} {input}\n    expected {expected}\n    got      {got}"));
        }
    }
    fn finish(self) {
        assert!(self.0.is_empty(), "{} differences:\n{}", self.0.len(), self.0[..self.0.len().min(25)].join("\n"));
    }
}

#[test]
fn addresses_are_accepted_alike() {
    let mut diff = Diff::default();
    let all = fixture("addresses");
    // Only acceptance and the normalised address matter, not the wording.
    for row in all["online"].as_array().unwrap() {
        let expected = row[1].get("ok").cloned().unwrap_or(Value::Null);
        let got = urls::online_base(row[0].as_str().unwrap()).map_or(Value::Null, |s| json!(s));
        diff.check("online", &row[0], &expected, got);
    }
    diff.finish();
}

#[test]
fn charts_match() {
    let all = fixture("charts");
    let mut diff = Diff::default();
    // The service sends rows from new to old.
    let rows = |v: &Value| {
        let mut rows = v.as_array().unwrap().clone();
        rows.reverse();
        quotes::records(&json!(rows)).unwrap()
    };
    for (i, case) in all["charts"].as_array().unwrap().iter().enumerate() {
        let (start, end) = (case["start"].as_i64().unwrap(), case["end"].as_i64().unwrap());
        let got = quotes::chart_points(&rows(&case["rows"]), start, end, case["interval"].as_f64());
        let got: Vec<Value> = got.iter().map(|p| json!([p.time as i64, p.price, p.segment])).collect();
        let expected: Vec<Value> =
            case["points"].as_array().unwrap().iter().map(|p| json!([p[0], p[1].as_f64().unwrap(), p[2]])).collect();
        diff.check("chart", &json!(i), &json!(expected), json!(got));
    }
    let converted = quotes::convert_metal(&rows(&all["metal"]), &rows(&all["fx"]));
    let expected = all["converted"].as_array().unwrap();
    assert_eq!(converted.len(), expected.len());
    for (got, want) in converted.iter().zip(expected) {
        assert_eq!(got.time, want[0].as_f64());
        assert!((got.price.unwrap() - want[1].as_f64().unwrap()).abs() < 1e-9);
    }
    let history = |v: &Value| History {
        points: v
            .as_array()
            .unwrap()
            .iter()
            .map(|p| Point { time: p[0].as_f64().unwrap(), price: p[1].as_f64().unwrap(), segment: 0 })
            .collect(),
        ..Default::default()
    };
    for row in all["keep"].as_array().unwrap() {
        let got = quotes::keep_better(&history(&row[0]), history(&row[1]));
        let points: Vec<Value> = got.points.iter().map(|p| json!([p.time as i64, p.price as i64])).collect();
        diff.check("keep", &json!([row[0], row[1]]), &json!([row[2], row[3]]), json!([points, got.stale]));
    }
    diff.finish();
}

#[test]
fn music_names_match() {
    let all = fixture("music");
    let mut diff = Diff::default();
    for row in all["normalize"].as_array().unwrap() {
        diff.check("normalize", &row[0], &row[1], json!(library::music_name(row[0].as_str().unwrap())));
    }
    for row in all["track_names"].as_array().unwrap() {
        diff.check("names", &row[0], &row[1], json!(library::track_names(row[0].as_str().unwrap())));
    }
    diff.finish();
}
