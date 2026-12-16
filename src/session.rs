//! Every loaded file and what has been made from it, answering the page's messages. The browser build runs one of these
//! in its worker (through `wasm`); the desktop app holds one natively. Both send the same messages and get the same
//! replies, so what the page does is decided here once.
//!
//! A request is a JSON object with a `type`; `load` and `unzip` also carry the file's bytes. A reply is a JSON object,
//! with any files it returns beside it in `blobs`.

use crate::engine::{self, Combiner, Made, Repaired, Tables};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;

pub struct Reply {
    pub json: String,
    pub blobs: Vec<Vec<u8>>,
}

impl Reply {
    fn json(v: Value) -> Reply {
        Reply { json: v.to_string(), blobs: Vec::new() }
    }
    fn text(json: String) -> Reply {
        Reply { json, blobs: Vec::new() }
    }
    fn file(v: Value, bytes: Vec<u8>) -> Reply {
        Reply { json: v.to_string(), blobs: vec![bytes] }
    }
}

struct Loaded {
    name: String,
    bytes: Arc<Vec<u8>>,
}

#[derive(Default)]
pub struct Session {
    loaded: HashMap<u32, Loaded>,
    results: HashMap<u32, Repaired>,
    /// The CSV tables made for each file, kept until the file's repaired version changes.
    exported: HashMap<u32, Tables>,
    /// The files a split (`split:ID`) or a merge (`merge`) made, until the next one replaces them.
    made: HashMap<String, Made>,
    combiner: Combiner,
}

/// The fields of a request.
struct Ask<'a>(&'a Value);

impl Ask<'_> {
    fn str(&self, key: &str) -> &str {
        self.0[key].as_str().unwrap_or("")
    }
    fn num(&self, key: &str) -> usize {
        self.0[key].as_u64().unwrap_or(0) as usize
    }
    fn flag(&self, key: &str) -> bool {
        self.0[key].as_bool().unwrap_or(false)
    }
    fn id(&self) -> u32 {
        self.num("id") as u32
    }
    fn ids(&self) -> Vec<u32> {
        self.0["ids"].as_array().map(|a| a.iter().filter_map(|v| v.as_u64()).map(|v| v as u32).collect()).unwrap_or_default()
    }
    /// The time the page sends, for audit records: the browser build has no clock of its own.
    fn now(&self) -> u32 {
        self.0["now"].as_u64().unwrap_or(0) as u32
    }
}

fn parsed(s: &str) -> Value {
    serde_json::from_str(s).unwrap_or(Value::Null)
}

fn summary(id: u32, r: &Repaired) -> Reply {
    let sizes: Vec<usize> = (0..r.piece_count()).map(|i| r.piece_size(i)).collect();
    let head = json!({
        "type": "repaired", "id": id, "exit": r.exit_code(), "fatal": r.fatal(), "pieces": r.piece_count(),
        "sizes": sizes, "ext": r.extension(), "edited": r.edited(),
    })
    .to_string();
    // The report can be large, so its JSON is joined on rather than parsed and written out again.
    Reply::text(format!("{},\"report\":{}}}", &head[..head.len() - 1], r.report_json().trim_end()))
}

fn made_reply(t: &Made) -> Reply {
    let files: Vec<Value> = (0..t.count()).map(|i| json!({ "name": t.name(i), "parts": t.parts(i), "wafers": t.wafers(i), "size": t.size(i) })).collect();
    Reply::json(json!({ "type": "made", "files": files, "notes": parsed(&t.notes()) }))
}

impl Session {
    pub fn new() -> Session {
        Session::default()
    }

    /// Answer one request. `data` is the file's bytes for `load` and `unzip`, and empty otherwise.
    pub fn handle(&mut self, request: &str, data: Vec<u8>) -> Result<Reply, String> {
        let v: Value = serde_json::from_str(request).map_err(|e| format!("unreadable request: {e}"))?;
        let m = Ask(&v);
        let id = m.id();
        match m.str("type") {
            "about" => Ok(Reply::json(json!({ "type": "about", "version": env!("CARGO_PKG_VERSION"), "built": env!("STDF_TOOLS_BUILT") }))),
            "unzip" => {
                let z = engine::unzip(&data)?;
                let names: Vec<String> = (0..z.count()).map(|i| z.name(i)).collect();
                let blobs = (0..z.count()).map(|i| z.bytes(i)).collect();
                Ok(Reply { json: json!({ "type": "unzipped", "names": names, "skipped": z.skipped() }).to_string(), blobs })
            }
            "load" => Ok(self.load(id, m.str("name"), data)),
            "repair" => {
                let src = self.loaded.get(&id).ok_or("the file is not loaded")?;
                let o = Ask(&m.0["opts"]);
                self.results.remove(&id);
                self.exported.remove(&id);
                let r = engine::repair(&src.name, src.bytes.clone(), o.str("format"), o.str("to"), o.flag("synthesise"), o.flag("dropUnknown"), o.flag("dropUnclosed"), o.flag("addSummaries"), o.flag("addAtr"), m.now());
                let reply = summary(id, &r);
                self.results.insert(id, r);
                Ok(reply)
            }
            "records" => {
                let j = self.result(id)?.records_json(m.num("piece"), m.num("from"), m.num("count"), m.flag("edit"), m.str("view") == "atdf");
                Ok(Reply::text(format!("{{\"type\":\"records\",\"data\":{j}}}")))
            }
            "types" => {
                let j = self.result_mut(id)?.record_types(m.num("piece"));
                Ok(Reply::text(format!("{{\"type\":\"types\",\"data\":{j}}}")))
            }
            "found" => {
                let r = self.result_mut(id)?;
                let s = parsed(&r.search(m.num("piece"), m.str("kind"), m.str("text"), m.str("view") == "atdf"));
                let j = r.found_json(m.num("piece"), m.num("from"), m.num("count"), m.flag("edit"), m.str("view") == "atdf");
                Ok(Reply::text(format!("{{\"type\":\"found\",\"capped\":{},\"data\":{j}}}", s["capped"])))
            }
            "piece" => Ok(Reply::file(json!({ "type": "piece" }), self.result(id)?.piece(m.num("piece")))),
            "text" => Ok(Reply::json(json!({ "type": "text", "text": self.result(id)?.report_text() }))),
            "validate" => {
                let mut out = parsed(&self.result(id)?.validate_edit(m.num("piece"), m.num("index"), m.str("field"), m.str("kind"), m.str("text")));
                out["type"] = json!("validated");
                Ok(Reply::json(out))
            }
            "apply" => {
                self.exported.remove(&id);
                let o = Ask(&m.0["opts"]);
                let r = self.results.get_mut(&id).ok_or("the file has not been repaired")?;
                r.apply_edits(m.num("piece"), m.str("edits"), o.flag("synthesise"), o.flag("dropUnknown"), o.flag("dropUnclosed"), o.flag("addSummaries"), o.flag("addAtr"), m.now())?;
                Ok(summary(id, r))
            }
            "revert" => {
                self.exported.remove(&id);
                let r = self.result_mut(id)?;
                r.revert();
                Ok(summary(id, r))
            }
            "export" => {
                self.exported.remove(&id);
                let names: Vec<&str> = m.0["tables"].as_array().map(|a| a.iter().filter_map(|v| v.as_str()).collect()).unwrap_or_default();
                let t = self.result(id)?.export_csv(&names.join(","), m.num("maxBytes"))?;
                let tables: Vec<Value> = (0..t.count()).map(|i| json!({ "name": t.name(i), "rows": t.rows(i), "size": t.size(i) })).collect();
                self.exported.insert(id, t);
                Ok(Reply::json(json!({ "type": "exported", "tables": tables })))
            }
            "export-preview" => {
                let (t, i) = self.table(id, m.str("table"))?;
                Ok(Reply::json(json!({ "type": "export-preview", "text": t.preview(i, m.num("lines")) })))
            }
            "export-bytes" => {
                let (t, i) = self.table(id, m.str("table"))?;
                Ok(Reply::file(json!({ "type": "export-bytes" }), t.bytes(i)))
            }
            // Splitting and merging work on the repaired records, which are held until the file is removed.
            "combine-add" => {
                if !self.combiner.has(id) {
                    let src = self.loaded.get(&id).ok_or("the file is not loaded")?;
                    self.combiner.add(id, &src.name, &src.bytes)?;
                }
                Ok(Reply::json(json!({ "type": "combine-added" })))
            }
            "split" => {
                let key = format!("split:{id}");
                self.made.remove(&key);
                let t = self.combiner.split(id, m.str("by"), m.str("to"), m.now())?;
                let reply = made_reply(&t);
                self.made.insert(key, t);
                Ok(reply)
            }
            "merge-check" => {
                let j = self.combiner.merge_check(&m.ids())?;
                Ok(Reply::text(format!("{{\"type\":\"merge-checked\",\"check\":{j}}}")))
            }
            "merge" => {
                self.made.remove("merge");
                let t = self.combiner.merge(&m.ids(), m.str("to"), m.now(), m.str("name"))?;
                let reply = made_reply(&t);
                self.made.insert("merge".into(), t);
                Ok(reply)
            }
            "made-bytes" => {
                let t = self.made.get(m.str("key")).ok_or("those files are no longer held")?;
                Ok(Reply::file(json!({ "type": "made-bytes" }), t.bytes(m.num("i"))))
            }
            "free" => {
                self.free(id);
                Ok(Reply::json(json!({ "type": "freed" })))
            }
            other => Err(format!("unknown request: {other}")),
        }
    }

    /// Keep a file and say what it holds.
    pub fn load(&mut self, id: u32, name: &str, data: Vec<u8>) -> Reply {
        let bytes = Arc::new(data);
        let s = engine::inspect(name, &bytes, "auto");
        let head = json!({ "type": "loaded", "id": id, "text": s.text(), "size": bytes.len() }).to_string();
        self.loaded.insert(id, Loaded { name: name.to_string(), bytes });
        Reply::text(format!("{},\"info\":{}}}", &head[..head.len() - 1], s.json().trim_end()))
    }

    /// Forget a file and everything made from it.
    pub fn free(&mut self, id: u32) {
        self.combiner.remove(id);
        self.made.remove(&format!("split:{id}"));
        self.results.remove(&id);
        self.exported.remove(&id);
        self.loaded.remove(&id);
    }

    fn result(&self, id: u32) -> Result<&Repaired, String> {
        self.results.get(&id).ok_or_else(|| "the file has not been repaired".into())
    }

    fn result_mut(&mut self, id: u32) -> Result<&mut Repaired, String> {
        self.results.get_mut(&id).ok_or_else(|| "the file has not been repaired".into())
    }

    fn table(&self, id: u32, name: &str) -> Result<(&Tables, usize), String> {
        let t = self.exported.get(&id).ok_or("the tables have not been made")?;
        let i = (0..t.count()).find(|&i| t.name(i) == name).ok_or("no such table")?;
        Ok((t, i))
    }
}
