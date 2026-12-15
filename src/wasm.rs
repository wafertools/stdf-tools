//! The browser build: the same repair, called from JavaScript (see `web/`).

use crate::check::Options;
use crate::record::Rec;
use crate::inspect::{index_issues, resolve, Mark};
use crate::report::{Action, Issue};
use crate::{decompress, edit, inspect, repair_bytes, Format, Outcome};
use wasm_bindgen::prelude::*;

/// What `revert` brings back: the result as it was before the first edit.
struct Before {
    pieces: Vec<Vec<u8>>,
    groups: Vec<Vec<Rec>>,
    src: Vec<usize>,
    marks: Vec<Vec<Mark>>,
    issues: Vec<Issue>,
    summary: [u64; 5],
    datas: usize,
}

/// One repaired input. Large byte arrays are copied out one piece at a time.
#[wasm_bindgen]
pub struct Repaired {
    out: Outcome,
    /// Buffers that stretches of records were left in: the input after decompression, then each edited file.
    datas: Vec<Vec<u8>>,
    /// For each piece, which buffer its stretches are read from.
    src: Vec<usize>,
    /// For each piece: the values the tool or the person editing wrote, by record position.
    marks: Vec<Vec<Mark>>,
    before: Option<Before>,
    /// The last search: (file, record type, text) and the positions it found.
    found: Option<(usize, String, String, Vec<u32>, bool)>,
    /// Record types of one file, as JSON.
    types: Option<(usize, String)>,
    format: Format,
    ext: &'static str,
}

/// The most matches a search keeps.
const SEARCH_LIMIT: usize = 10_000;

fn summary(r: &crate::report::Report) -> [u64; 5] {
    [r.records_read, r.records_written, r.records_repaired, r.records_dropped, r.records_synthesised]
}

#[wasm_bindgen]
impl Repaired {
    /// 0 clean, 1 repaired, 2 unrecoverable.
    pub fn exit_code(&self) -> i32 {
        self.out.report.exit_code()
    }
    pub fn report_json(&self) -> String {
        self.out.report.to_json()
    }
    pub fn report_text(&self) -> String {
        self.out.report.to_text()
    }
    pub fn fatal(&self) -> Option<String> {
        self.out.report.fatal.clone()
    }
    /// The number of files in the result: more than one when the input held several files joined end to end.
    pub fn piece_count(&self) -> usize {
        self.out.pieces.len()
    }
    pub fn piece(&self, i: usize) -> Vec<u8> {
        self.out.pieces.get(i).cloned().unwrap_or_default()
    }
    /// The size in bytes of piece `i`.
    pub fn piece_size(&self, i: usize) -> usize {
        self.out.pieces.get(i).map(|p| p.len()).unwrap_or(0)
    }
    /// "stdf" or "atdf": what the pieces are.
    pub fn extension(&self) -> String {
        self.ext.to_string()
    }
    /// `count` records of piece `i` starting at `from`, as JSON with each value as text and a mark on each value the tool wrote.
    /// With `edit`, each field also carries what it accepts, or why it cannot be edited.
    pub fn records_json(&self, i: usize, from: usize, count: usize, edit: bool) -> String {
        match self.out.groups.get(i) {
            Some(g) => {
                inspect::records_json(g, &self.datas[self.src[i]], self.out.order, &self.marks[i], from, count, edit)
            }
            None => "{\"total\":0,\"records\":[]}".into(),
        }
    }

    /// The record types of piece `i` with their counts, as `[[name, count], ...]`.
    pub fn record_types(&mut self, i: usize) -> String {
        if let Some((p, j)) = &self.types {
            if *p == i {
                return j.clone();
            }
        }
        let j = match self.out.groups.get(i) {
            Some(g) => {
                let t = inspect::record_types(g, &self.datas[self.src[i]], self.out.order);
                format!("[{}]", t.iter().map(|(n, c)| format!("[{},{c}]", crate::report::jstr(n))).collect::<Vec<_>>().join(","))
            }
            None => "[]".into(),
        };
        self.types = Some((i, j.clone()));
        j
    }

    /// Search piece `i`: `kind` is a record type or empty, `text` is searched for in field names and values (or
    /// `FIELD=text`). Answers `{"count":N,"capped":bool}`; `found_json` then pages the matches.
    pub fn search(&mut self, i: usize, kind: &str, text: &str) -> String {
        if let Some((p, k, t, idx, capped)) = &self.found {
            if *p == i && k == kind && t == text {
                return format!("{{\"count\":{},\"capped\":{capped}}}", idx.len());
            }
        }
        let Some(g) = self.out.groups.get(i) else { return "{\"count\":0,\"capped\":false}".into() };
        let q = inspect::Query::new(kind, text);
        let (idx, capped) = inspect::search(g, &self.datas[self.src[i]], self.out.order, &q, SEARCH_LIMIT);
        let r = format!("{{\"count\":{},\"capped\":{capped}}}", idx.len());
        self.found = Some((i, kind.to_string(), text.to_string(), idx, capped));
        r
    }

    /// `count` of the records the last search found, from the `from`th, as JSON like `records_json`.
    pub fn found_json(&self, i: usize, from: usize, count: usize, edit: bool) -> String {
        match (&self.found, self.out.groups.get(i)) {
            (Some((p, _, _, idx, capped)), Some(g)) if *p == i => {
                let end = (from + count).min(idx.len());
                let page = if from < end { &idx[from..end] } else { &idx[0..0] };
                let j = inspect::records_at_json(g, &self.datas[self.src[i]], self.out.order, &self.marks[i], page, edit);
                // The total is the number of matches, not the page.
                j.replacen(&format!("\"total\":{}", page.len()), &format!("\"total\":{},\"capped\":{capped}", idx.len()), 1)
            }
            _ => "{\"total\":0,\"capped\":false,\"records\":[]}".into(),
        }
    }

    /// Whether any edit is applied.
    pub fn edited(&self) -> bool {
        self.before.is_some()
    }

    /// Check one change without making it. `kind` is "set", "missing" or "delete". Answers `{"ok":true,"shown":...}` or
    /// `{"ok":false,"error":...}`.
    pub fn validate_edit(&self, piece: usize, index: usize, field: &str, kind: &str, text: &str) -> String {
        let change = match kind {
            "set" => edit::Change::Set(text.to_string()),
            "missing" => edit::Change::Missing,
            _ => return "{\"ok\":true,\"shown\":\"\"}".into(),
        };
        let Some(p) = self.out.pieces.get(piece) else { return "{\"ok\":false,\"error\":\"no such file\"}".into() };
        match edit::validate(p, self.format, self.out.order, index, field, &change) {
            Ok(shown) => format!("{{\"ok\":true,\"shown\":{}}}", crate::report::jstr(&shown)),
            Err(e) => format!("{{\"ok\":false,\"error\":{}}}", crate::report::jstr(&e)),
        }
    }

    /// Apply edits to one piece and check the result again. `edits` is lines of `index TAB kind TAB field TAB text`.
    /// An error lists what was refused, one `index TAB field TAB reason` per line; nothing is changed then.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_edits(&mut self, piece: usize, edits: &str, synthesise: bool, drop_unknown: bool, drop_unclosed_parts: bool, add_atr: bool, now: u32) -> Result<(), String> {
        let list = edit::parse_edits(edits)?;
        let Some(source) = self.out.pieces.get(piece) else { return Err("no such file".into()) };
        // Where the marks and issue links of this file are now, so that they can be found again after the edit.
        let mut carry: Vec<usize> = self.marks[piece].iter().map(|m| m.index).collect();
        carry.extend(self.out.report.issues.iter().filter_map(|i| i.link.filter(|l| l.0 == piece).map(|l| l.1)));
        carry.sort_unstable();
        carry.dedup();
        let patched = edit::patch_carry(source, self.format, self.out.order, &list, &carry).map_err(|errs| {
            errs.iter().map(|e| format!("{}\t{}\t{}", e.index, e.field, e.message)).collect::<Vec<_>>().join("\n")
        })?;
        let opts = Options { synthesise, drop_unknown, drop_unclosed_parts, audit_time: if add_atr { Some(now) } else { None }, to: None, ..Options::default() };
        let mut fresh = repair_bytes(&self.out.report.file, &patched.bytes, Some(self.format), &opts);
        if let Some(f) = &fresh.report.fatal {
            return Err(format!("0\t\tthe edited file cannot be read: {f}"));
        }
        for i in &mut fresh.report.issues {
            i.edited = true;
        }
        edit::add_to_report(&patched.notes, &mut fresh.report);

        // Keep the state before the first edit, so that `revert` can bring it back.
        let was = Before {
            pieces: std::mem::take(&mut self.out.pieces),
            groups: std::mem::take(&mut self.out.groups),
            src: std::mem::take(&mut self.src),
            marks: std::mem::take(&mut self.marks),
            issues: std::mem::take(&mut self.out.report.issues),
            summary: summary(&self.out.report),
            datas: self.datas.len(),
        };
        // The report lists what was found in the input, then what the edits and the check afterwards found.
        let old_count = was.issues.len();
        let mut all: Vec<Issue> = was.issues.iter().cloned().chain(fresh.report.issues.iter().cloned()).collect();

        // What must be found again in the edited file: marks and issue links that were carried over, and the new ones.
        enum Goal {
            Mark(Option<String>, Action),
            Link(usize),
        }
        let mut wanted: Vec<(u64, String)> = Vec::new();
        let mut goals: Vec<Goal> = Vec::new();
        for m in &was.marks[piece] {
            let replaced = patched.notes.iter().any(|n| n.old_index == m.index && n.field == m.field && n.action == Action::Edited);
            if let (Some(&at), false) = (patched.moved.get(&m.index), replaced) {
                wanted.push((at, m.rec.clone()));
                goals.push(Goal::Mark(m.field.clone(), m.action));
            }
        }
        for (k, i) in all.iter_mut().enumerate().take(old_count) {
            if let Some((p, idx)) = i.link {
                if p == piece {
                    i.link = None;
                    if let Some(&at) = patched.moved.get(&idx) {
                        wanted.push((at, i.rec.clone()));
                        goals.push(Goal::Link(k));
                    }
                }
            }
        }
        for (k, i) in all.iter().enumerate().skip(old_count) {
            if let Some(at) = i.at {
                wanted.push((at, i.rec.clone()));
                goals.push(Goal::Link(k));
                if i.action.changes_file() {
                    wanted.push((at, i.rec.clone()));
                    goals.push(Goal::Mark(i.field.clone(), i.action));
                }
            }
        }
        let mut new_marks = Vec::new();
        if let Some(g) = fresh.groups.first() {
            for (w, idx) in resolve(g, &patched.bytes, self.out.order, &wanted) {
                match &goals[w] {
                    Goal::Mark(field, action) => new_marks.push(Mark { index: idx, rec: wanted[w].1.clone(), field: field.clone(), action: *action }),
                    Goal::Link(k) => all[*k].link = Some((piece, idx)),
                }
            }
        }

        let at = self.datas.len();
        self.datas.push(patched.bytes);
        for (k, pc) in was.pieces.iter().enumerate() {
            if k == piece {
                for (n, (np, ng)) in fresh.pieces.drain(..).zip(fresh.groups.drain(..)).enumerate() {
                    self.out.pieces.push(np);
                    self.out.groups.push(ng);
                    self.src.push(at);
                    self.marks.push(if n == 0 { std::mem::take(&mut new_marks) } else { Vec::new() });
                }
            } else {
                self.out.pieces.push(pc.clone());
                self.out.groups.push(was.groups[k].clone());
                self.src.push(was.src[k]);
                self.marks.push(was.marks[k].clone());
            }
        }
        self.out.report.issues = all;
        let s = summary(&fresh.report);
        self.out.report.records_read = s[0];
        self.out.report.records_written = s[1];
        self.out.report.records_repaired = s[2];
        self.out.report.records_dropped = s[3];
        self.out.report.records_synthesised = s[4];
        self.found = None;
        self.types = None;
        if self.before.is_none() {
            self.before = Some(was);
        }
        Ok(())
    }

    /// Undo every applied edit.
    pub fn revert(&mut self) {
        self.found = None;
        self.types = None;
        if let Some(b) = self.before.take() {
            self.out.pieces = b.pieces;
            self.out.groups = b.groups;
            self.src = b.src;
            self.marks = b.marks;
            self.out.report.issues = b.issues;
            self.out.report.records_read = b.summary[0];
            self.out.report.records_written = b.summary[1];
            self.out.report.records_repaired = b.summary[2];
            self.out.report.records_dropped = b.summary[3];
            self.out.report.records_synthesised = b.summary[4];
            self.datas.truncate(b.datas);
        }
    }
}

fn fmt(s: &str) -> Option<Format> {
    match s {
        "stdf" => Some(Format::Stdf),
        "atdf" => Some(Format::Atdf),
        _ => None,
    }
}

/// `format` and `to` are "stdf", "atdf", or anything else for "decide from the content" / "keep the input's format".
#[wasm_bindgen]
#[allow(clippy::too_many_arguments)]
pub fn repair(name: &str, data: &[u8], format: &str, to: &str, synthesise: bool, drop_unknown: bool, drop_unclosed_parts: bool, add_atr: bool, now: u32) -> Repaired {
    console_error_panic_hook::set_once();
    let opts = Options { synthesise, drop_unknown, drop_unclosed_parts, audit_time: if add_atr { Some(now) } else { None }, to: fmt(to), ..Options::default() };
    // Compressed input arrives as raw bytes with no file name to go by, so it is recognised by content.
    let (bytes, note) = match decompress(data.to_vec()) {
        Ok(b) => (b, None),
        Err(e) => (Vec::new(), Some(e)),
    };
    let mut out = repair_bytes(name, &bytes, fmt(format), &opts);
    if let Some(e) = note {
        out.report.fatal = Some(format!("cannot decompress: {e}"));
        out.pieces.clear();
        out.groups.clear();
    }
    let input = fmt(format).unwrap_or_else(|| crate::detect_format(&bytes));
    let format = fmt(to).unwrap_or(input);
    let ext = match format {
        Format::Stdf => "stdf",
        Format::Atdf => "atdf",
    };
    let n = out.pieces.len();
    // Which record each issue is about, and which values the tool wrote.
    let mut marks = Vec::new();
    let mut links = Vec::new();
    for (k, g) in out.groups.iter().enumerate() {
        let (m, l) = index_issues(g, &bytes, out.order, &out.report.issues);
        marks.push(m);
        links.extend(l.into_iter().map(|(issue, idx)| (issue, k, idx)));
    }
    for (issue, k, idx) in links {
        out.report.issues[issue].link = Some((k, idx));
    }
    Repaired { out, datas: vec![bytes], src: vec![0; n], marks, before: None, found: None, types: None, format, ext }
}

/// A read-only summary of one file, as JSON for the page to draw and as text to download.
#[wasm_bindgen]
pub struct Inspected {
    json: String,
    text: String,
}

#[wasm_bindgen]
impl Inspected {
    pub fn json(&self) -> String {
        self.json.clone()
    }
    pub fn text(&self) -> String {
        self.text.clone()
    }
}

/// The same summary as `stdf-tools inspect`. `format` is "stdf", "atdf", or anything else to decide from the content.
#[wasm_bindgen]
pub fn inspect(name: &str, data: &[u8], format: &str) -> Inspected {
    console_error_panic_hook::set_once();
    let compression = if data.starts_with(&[0x1f, 0x8b]) {
        Some("gzip")
    } else if data.starts_with(b"BZh") {
        Some("bzip2")
    } else {
        None
    };
    let s = match decompress(data.to_vec()) {
        Ok(bytes) => crate::summary::summarise_bytes(name, &bytes, fmt(format), compression),
        Err(e) => crate::summary::Summary {
            name: name.to_string(),
            format: fmt(format).unwrap_or_else(|| crate::detect_format(data)),
            size: data.len() as u64,
            compression,
            order: None,
            files: Vec::new(),
            errors: 1,
            warnings: 0,
            top_defects: Vec::new(),
            exit_code: 2,
            fatal: Some(format!("cannot decompress: {e}")),
        },
    };
    Inspected { json: s.to_json(), text: s.to_text() }
}
