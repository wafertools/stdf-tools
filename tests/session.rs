//! The messages the page sends, answered by the one session both builds use.

mod common;

use common::{valid_file, E};
use serde_json::{json, Value};
use stdf_tools::session::Session;

fn ask(s: &mut Session, m: Value) -> (Value, Vec<Vec<u8>>) {
    let r = s.handle(&m.to_string(), Vec::new()).unwrap_or_else(|e| panic!("{m}: {e}"));
    (serde_json::from_str(&r.json).unwrap_or_else(|e| panic!("{m}: {e}: {}", r.json)), r.blobs)
}

fn opts() -> Value {
    json!({ "format": "auto", "to": "keep", "synthesise": true, "dropUnknown": false, "dropUnclosed": false, "addSummaries": false, "addAtr": true })
}

fn loaded() -> Session {
    let mut s = Session::new();
    let data = valid_file(E::Le);
    let r = s.handle(&json!({ "type": "load", "id": 1, "name": "t.stdf" }).to_string(), data).unwrap();
    let v: Value = serde_json::from_str(&r.json).unwrap();
    assert_eq!(v["info"]["exit_code"], 0);
    assert!(v["text"].as_str().unwrap().contains("clean"));
    s
}

#[test]
fn a_file_is_repaired_read_searched_and_exported() {
    let mut s = loaded();
    let (r, _) = ask(&mut s, json!({ "type": "repair", "id": 1, "opts": opts(), "now": 1 }));
    assert_eq!((r["exit"].as_i64(), r["pieces"].as_u64(), r["report"]["summary"]["errors"].as_u64()), (Some(0), Some(1), Some(0)));
    let (_, file) = ask(&mut s, json!({ "type": "piece", "id": 1, "piece": 0 }));
    assert_eq!(file[0], valid_file(E::Le));
    let (r, _) = ask(&mut s, json!({ "type": "records", "id": 1, "piece": 0, "from": 0, "count": 2, "edit": false }));
    assert_eq!(r["data"]["records"].as_array().unwrap().len(), 2);
    let (r, _) = ask(&mut s, json!({ "type": "found", "id": 1, "piece": 0, "kind": "PRR", "text": "", "from": 0, "count": 10, "edit": false }));
    assert_eq!(r["data"]["total"], 4);
    let (r, _) = ask(&mut s, json!({ "type": "export", "id": 1, "tables": ["parts"], "maxBytes": 1_000_000 }));
    assert_eq!(r["tables"][0]["rows"].as_f64(), Some(4.0));
    let (_, csv) = ask(&mut s, json!({ "type": "export-bytes", "id": 1, "table": "parts" }));
    assert_eq!(String::from_utf8_lossy(&csv[0]).lines().count(), 5);
}

#[test]
fn a_file_is_split_and_forgotten() {
    let mut s = loaded();
    ask(&mut s, json!({ "type": "combine-add", "id": 1 }));
    let (r, _) = ask(&mut s, json!({ "type": "split", "id": 1, "by": "wafer", "to": "", "now": 1 }));
    assert_eq!(r["files"].as_array().unwrap().len(), 1);
    let (_, f) = ask(&mut s, json!({ "type": "made-bytes", "key": "split:1", "i": 0 }));
    assert!(!f[0].is_empty());
    ask(&mut s, json!({ "type": "free", "id": 1 }));
    assert!(s.handle(&json!({ "type": "repair", "id": 1, "opts": opts() }).to_string(), Vec::new()).is_err());
    assert!(s.handle(&json!({ "type": "made-bytes", "key": "split:1", "i": 0 }).to_string(), Vec::new()).is_err());
}

#[test]
fn the_engine_says_which_it_is() {
    let (r, _) = ask(&mut Session::new(), json!({ "type": "about" }));
    assert_eq!(r["version"], env!("CARGO_PKG_VERSION"));
    let built = r["built"].as_str().unwrap();
    assert!(built.len() == 10 && built.starts_with("20"), "{built}");
}

#[test]
fn a_bad_request_is_an_error_not_a_panic() {
    let mut s = Session::new();
    assert!(s.handle("not json", Vec::new()).is_err());
    assert!(s.handle(r#"{"type":"nonsense"}"#, Vec::new()).is_err());
    assert!(s.handle(r#"{"type":"records","id":9}"#, Vec::new()).is_err());
}
