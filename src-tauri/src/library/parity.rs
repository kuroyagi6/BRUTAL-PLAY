//! Parity with Electron. `golden.json` is what electron/scanMetadata.cjs
//! `extract(p, await mm.parseFile(p))` returned for each fixture, produced by
//! `node src-tauri/tests/fixtures/library/dump.cjs --golden` (see that file).
//! The Rust scan must reproduce it field for field, cover bytes included.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join("library")
}

fn run(files: &[PathBuf]) -> Vec<Value> {
    let paths: Vec<Value> = files.iter().map(|p| Value::String(p.to_string_lossy().into_owned())).collect();
    super::scan::for_diff(super::scan::scan_entries(&paths, &|_| None, &|_, _| {}))
}

/// JS `String(n)` for the numbers extract() returns (Rust's float Display is
/// also the shortest round-trip form, without exponents in this range).
fn js_string(n: &serde_json::Number) -> String {
    match (n.as_i64(), n.as_f64()) {
        (Some(i), _) => i.to_string(),
        (None, Some(f)) if f.fract() == 0.0 && f.abs() < 1e21 => format!("{}", f as i128),
        (None, Some(f)) => format!("{f}"),
        _ => n.to_string(),
    }
}

/// Golden numbers are stored as `{ "num": String(n) }` (see dump.cjs), so
/// they are compared exactly, without serde_json's float parser in the way.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Object(x), Value::Number(n)) if x.len() == 1 => {
            matches!(x.get("num"), Some(Value::String(text)) if js_string(n) == *text)
        }
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w)))
        }
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(v, w)| same(v, w)),
        _ => a == b,
    }
}

fn describe(name: &str, want: &Value, got: &Value) -> String {
    let mut lines = vec![format!("{name}:")];
    let empty = serde_json::Map::new();
    let w = want.as_object().unwrap_or(&empty);
    let g = got.as_object().unwrap_or(&empty);
    let mut keys: Vec<&String> = w.keys().chain(g.keys()).collect();
    keys.sort();
    keys.dedup();
    for k in keys {
        let (a, b) = (w.get(k), g.get(k));
        let equal = match (a, b) {
            (Some(a), Some(b)) => same(a, b),
            (None, None) => true,
            _ => false,
        };
        if !equal {
            let short = |v: Option<&Value>| {
                let s = v.map(|v| v.to_string()).unwrap_or_else(|| "(absent)".into());
                if s.len() > 120 {
                    format!("{}…", &s[..120])
                } else {
                    s
                }
            };
            lines.push(format!("  {k}: electron={} rust={}", short(a), short(b)));
        }
    }
    lines.join("\n")
}

#[test]
fn scan_matches_electron_extract_on_fixtures() {
    let dir = fixtures();
    let text = fs::read_to_string(dir.join("golden.json")).expect("golden.json");
    let golden: Vec<Value> = serde_json::from_str(&text).expect("golden parses");
    assert!(golden.len() >= 30, "golden covers the fixture set");
    let files: Vec<PathBuf> =
        golden.iter().map(|g| dir.join(g["path"].as_str().expect("golden path"))).collect();
    let got = run(&files);
    let mut diffs = Vec::new();
    for (want, mut have) in golden.iter().zip(got) {
        let name = want["path"].as_str().unwrap_or("?").to_string();
        // The golden stores bare file names.
        have["path"] = Value::String(name.clone());
        if !same(want, &have) {
            diffs.push(describe(&name, want, &have));
        }
    }
    assert!(diffs.is_empty(), "{} of {} fixtures differ:\n{}", diffs.len(), golden.len(), diffs.join("\n"));
}

/// Dump the Rust result for an arbitrary file list, for diffing against
/// dump.cjs on real libraries:
///   LIBPAR_LIST=<file with one path per line> LIBPAR_OUT=<out.json>
///   cargo test --lib library::parity::dump -- --ignored
#[test]
#[ignore]
fn dump() {
    let list = std::env::var("LIBPAR_LIST").expect("LIBPAR_LIST");
    let out = std::env::var("LIBPAR_OUT").expect("LIBPAR_OUT");
    let files: Vec<PathBuf> = fs::read_to_string(list)
        .expect("list")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(PathBuf::from)
        .collect();
    let got = run(&files);
    fs::write(Path::new(&out), serde_json::to_string_pretty(&got).expect("json")).expect("write");
}
