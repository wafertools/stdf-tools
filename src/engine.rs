//! A repaired or inspected file held in memory, and what the page asks of it: records, search, edits, tables, split and
//! merge. Used by `session`, which both the browser page and the desktop app talk to.

use crate::check::Options;
use crate::record::Rec;
use crate::inspect::{index_issues, resolve, Mark};
use crate::report::{Action, Issue};
use crate::{decompress, edit, inspect, repair_bytes, Format, Outcome};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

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
pub struct Repaired {
    out: Outcome,
    /// Buffers that stretches of records were left in: the input after decompression, then each edited file.
    datas: Vec<Arc<Vec<u8>>>,
    /// For each piece, which buffer its stretches are read from.
    src: Vec<usize>,
    /// For each piece: the values the tool or the person editing wrote, by record position.
    marks: Vec<Vec<Mark>>,
    before: Option<Before>,
    /// The last search: (file, record type, text) and the positions it found.
    found: Option<Found>,
    /// Record types of one file, as JSON.
    types: Option<(usize, String)>,
    format: Format,
    ext: &'static str,
}

/// A search's file, record type, view and text, the positions it found, and whether there were more.
type Found = (usize, String, (bool, String), Vec<u32>, bool);

/// The most matches a search keeps.
const SEARCH_LIMIT: usize = 10_000;

fn summary(r: &crate::report::Report) -> [u64; 5] {
    [r.records_read, r.records_written, r.records_repaired, r.records_dropped, r.records_synthesised]
}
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
    /// With `edit`, each field also carries what it accepts, or why it cannot be edited. With `atdf`, the fields are the
    /// ATDF ones, for the records ATDF has a form for.
    pub fn records_json(&self, i: usize, from: usize, count: usize, edit: bool, atdf: bool) -> String {
        match self.out.groups.get(i) {
            Some(g) => {
                inspect::records_json(g, &self.datas[self.src[i]], self.out.order, &self.marks[i], from, count, inspect::Shape { edit, atdf })
            }
            None => "{\"total\":0,\"records\":[]}".into(),
        }
    }

    /// The tables of the repaired file (every piece, as files 1, 2, ...) as CSV, for the tables named in `tables` (comma
    /// separated). Refuses when the CSV would pass `max_bytes`.
    pub fn export_csv(&self, tables: &str, max_bytes: usize) -> Result<Tables, String> {
        use crate::export::{export_records, Outputs, Table};
        let wanted: Vec<Table> = tables.split(',').filter_map(|n| Table::from_name(n.trim())).collect();
        if wanted.is_empty() {
            return Err("no table chosen".into());
        }
        let bufs: Vec<Rc<RefCell<Vec<u8>>>> = wanted.iter().map(|_| Rc::new(RefCell::new(Vec::new()))).collect();
        let used = Rc::new(Cell::new(0usize));
        let mut out = Outputs::new(&wanted, |t| {
            let k = wanted.iter().position(|&w| w == t).unwrap_or(0);
            Ok(Box::new(Capped { buf: bufs[k].clone(), used: used.clone(), max: max_bytes }))
        })
        .map_err(|e| e.to_string())?;
        for (k, g) in self.out.groups.iter().enumerate() {
            let marked: std::collections::HashSet<usize> = self.marks[k].iter().map(|m| m.index).collect();
            export_records(g, &self.datas[self.src[k]], self.out.order, &marked, k + 1, &mut out).map_err(|e| {
                if e.kind() == std::io::ErrorKind::OutOfMemory {
                    format!("the tables would be larger than {} MB; use the command-line program for this file", max_bytes / 1_048_576)
                } else {
                    format!("cannot write the tables: {e}")
                }
            })?;
        }
        out.finish().map_err(|e| e.to_string())?;
        let rows = wanted.iter().map(|&t| out.rows(t)).collect();
        drop(out);
        let bufs = bufs.into_iter().map(|b| Rc::try_unwrap(b).map(|c| c.into_inner()).unwrap_or_default()).collect();
        Ok(Tables { names: wanted.iter().map(|t| t.name()).collect(), bufs, rows })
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
    pub fn search(&mut self, i: usize, kind: &str, text: &str, atdf: bool) -> String {
        if let Some((p, k, t, idx, capped)) = &self.found {
            if *p == i && k == kind && t == &(atdf, text.to_string()) {
                return format!("{{\"count\":{},\"capped\":{capped}}}", idx.len());
            }
        }
        let Some(g) = self.out.groups.get(i) else { return "{\"count\":0,\"capped\":false}".into() };
        let q = inspect::Query::new(kind, text, atdf);
        let (idx, capped) = inspect::search(g, &self.datas[self.src[i]], self.out.order, &q, SEARCH_LIMIT);
        let r = format!("{{\"count\":{},\"capped\":{capped}}}", idx.len());
        self.found = Some((i, kind.to_string(), (atdf, text.to_string()), idx, capped));
        r
    }

    /// `count` of the records the last search found, from the `from`th, as JSON like `records_json`.
    pub fn found_json(&self, i: usize, from: usize, count: usize, edit: bool, atdf: bool) -> String {
        match (&self.found, self.out.groups.get(i)) {
            (Some((p, _, _, idx, capped)), Some(g)) if *p == i => {
                let end = (from + count).min(idx.len());
                let page = if from < end { &idx[from..end] } else { &idx[0..0] };
                let j = inspect::records_at_json(g, &self.datas[self.src[i]], self.out.order, &self.marks[i], page, inspect::Shape { edit, atdf });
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
            "atdf" => edit::Change::Atdf(text.to_string()),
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
    pub fn apply_edits(&mut self, piece: usize, edits: &str, synthesise: bool, drop_unknown: bool, drop_unclosed_parts: bool, add_summaries: bool, add_atr: bool, now: u32) -> Result<(), String> {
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
        let opts = Options { synthesise, drop_unknown, drop_unclosed_parts, add_summaries, audit_time: if add_atr { Some(now) } else { None }, to: None, earlier: patched.notes.iter().map(|n| (n.action, n.record.to_string(), n.field.clone())).collect(), ..Options::default() };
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
            let replaced = patched.notes.iter().any(|n| n.old_index == m.index && n.field.as_deref().zip(m.field.as_deref()).is_some_and(|(a, b)| crate::atdf_view::same_field(&n.record, a, b)) && n.action == Action::Edited);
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
        self.datas.push(Arc::new(patched.bytes));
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
#[allow(clippy::too_many_arguments)]
pub fn repair(name: &str, data: Arc<Vec<u8>>, format: &str, to: &str, synthesise: bool, drop_unknown: bool, drop_unclosed_parts: bool, add_summaries: bool, add_atr: bool, now: u32) -> Repaired {
    let opts = Options { synthesise, drop_unknown, drop_unclosed_parts, add_summaries, audit_time: if add_atr { Some(now) } else { None }, to: fmt(to), ..Options::default() };
    // Compressed input arrives as raw bytes with no file name to go by, so it is recognised by content.
    let compressed = data.starts_with(&[0x1f, 0x8b]) || data.starts_with(b"BZh");
    let (bytes, note) = if !compressed {
        (data, None)
    } else {
        match decompress(data.to_vec()) {
            Ok(b) => (Arc::new(b), None),
            Err(e) => (Arc::new(Vec::new()), Some(e)),
        }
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
pub struct Inspected {
    json: String,
    text: String,
}
impl Inspected {
    pub fn json(&self) -> String {
        self.json.clone()
    }
    pub fn text(&self) -> String {
        self.text.clone()
    }
}

/// The same summary as `stdf-tools inspect`. `format` is "stdf", "atdf", or anything else to decide from the content.
pub fn inspect(name: &str, data: &[u8], format: &str) -> Inspected {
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
            not_repaired: 0,
            top_defects: Vec::new(),
            exit_code: 2,
            fatal: Some(format!("cannot decompress: {e}")),
        },
    };
    Inspected { json: s.to_json(), text: s.to_text() }
}

/// Writes into a shared buffer and stops with `OutOfMemory` when all the tables together pass `max`.
struct Capped {
    buf: Rc<RefCell<Vec<u8>>>,
    used: Rc<Cell<usize>>,
    max: usize,
}

impl std::io::Write for Capped {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        if self.used.get() + b.len() > self.max {
            return Err(std::io::Error::new(std::io::ErrorKind::OutOfMemory, "too large"));
        }
        self.used.set(self.used.get() + b.len());
        self.buf.borrow_mut().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// CSV tables made from a repaired file. Each table is copied out when asked for.
pub struct Tables {
    names: Vec<&'static str>,
    bufs: Vec<Vec<u8>>,
    rows: Vec<u64>,
}
impl Tables {
    pub fn count(&self) -> usize {
        self.names.len()
    }
    pub fn name(&self, i: usize) -> String {
        self.names[i].to_string()
    }
    /// Data rows in table `i`, without the header.
    pub fn rows(&self, i: usize) -> f64 {
        self.rows[i] as f64
    }
    pub fn size(&self, i: usize) -> f64 {
        self.bufs[i].len() as f64
    }
    pub fn bytes(&self, i: usize) -> Vec<u8> {
        self.bufs[i].clone()
    }
    /// The header and the first `lines` rows, as text.
    pub fn preview(&self, i: usize, lines: usize) -> String {
        let b = &self.bufs[i];
        let mut end = 0;
        let mut seen = 0;
        while end < b.len() && seen <= lines {
            if b[end] == b'\n' {
                seen += 1;
            }
            end += 1;
        }
        String::from_utf8_lossy(&b[..end]).into_owned()
    }
}

/// The STDF and ATDF files found inside a zip archive.
pub struct Unzipped {
    files: Vec<(String, Vec<u8>)>,
    skipped: usize,
}
impl Unzipped {
    pub fn count(&self) -> usize {
        self.files.len()
    }
    pub fn name(&self, i: usize) -> String {
        self.files[i].0.clone()
    }
    pub fn bytes(&self, i: usize) -> Vec<u8> {
        self.files[i].1.clone()
    }
    /// How many other files (CSV, text, folders' copies) were left out.
    pub fn skipped(&self) -> usize {
        self.skipped
    }
}

/// Open a zip archive: each STDF or ATDF file in it becomes its own input.
pub fn unzip(data: &[u8]) -> Result<Unzipped, String> {
    let (files, skipped) = crate::archive::expand_bytes(data)?;
    Ok(Unzipped { files, skipped })
}

/// True when the bytes begin like a zip archive.
pub fn is_zip(data: &[u8]) -> bool {
    crate::archive::is_zip(data)
}

/// Files held for splitting and merging, by the page's file number.
#[derive(Default)]
pub struct Combiner {
    held: std::collections::HashMap<u32, Vec<crate::combine::Source>>,
}

/// The files a split or a merge made.
pub struct Made {
    files: Vec<crate::combine::Output>,
}
impl Made {
    pub fn count(&self) -> usize {
        self.files.len()
    }
    pub fn name(&self, i: usize) -> String {
        self.files[i].name.clone()
    }
    pub fn parts(&self, i: usize) -> f64 {
        self.files[i].parts as f64
    }
    pub fn wafers(&self, i: usize) -> f64 {
        self.files[i].wafers as f64
    }
    pub fn size(&self, i: usize) -> f64 {
        self.files[i].bytes.len() as f64
    }
    pub fn bytes(&self, i: usize) -> Vec<u8> {
        self.files[i].bytes.clone()
    }
    /// What was rebuilt or left unstated, as a JSON array of strings.
    pub fn notes(&self) -> String {
        let mut all: Vec<&str> = Vec::new();
        for f in &self.files {
            for n in &f.notes {
                if !all.contains(&n.as_str()) {
                    all.push(n);
                }
            }
        }
        format!("[{}]", all.iter().map(|n| crate::report::jstr(n)).collect::<Vec<_>>().join(","))
    }
}

fn to_format(s: &str) -> Option<Format> {
    match s {
        "stdf" => Some(Format::Stdf),
        "atdf" => Some(Format::Atdf),
        _ => None,
    }
}
impl Combiner {
    pub fn new() -> Combiner {
        Combiner { held: Default::default() }
    }

    /// Read and repair a file (as the default options would) and keep it for splitting and merging.
    /// Returns how many files it holds (more than one when files were joined end to end).
    pub fn add(&mut self, id: u32, name: &str, data: &[u8]) -> Result<usize, String> {
        let s = crate::combine::load(name, data, None)?;
        let n = s.len();
        self.held.insert(id, s);
        Ok(n)
    }

    pub fn remove(&mut self, id: u32) {
        self.held.remove(&id);
    }

    pub fn has(&self, id: u32) -> bool {
        self.held.contains_key(&id)
    }

    /// Split every file held under `id`. `by` is `wafer` or `head`; `to` is `stdf`, `atdf` or empty for the input's format.
    /// A zero `now` writes no Audit Trail Record.
    pub fn split(&self, id: u32, by: &str, to: &str, now: u32) -> Result<Made, String> {
        let list = self.held.get(&id).ok_or("the file is not loaded")?;
        let by = if by == "head" { crate::combine::By::Head } else { crate::combine::By::Wafer };
        let mut files = Vec::new();
        for s in list {
            files.extend(crate::combine::split(s, by, to_format(to), if now == 0 { None } else { Some(now) })?);
        }
        Ok(Made { files })
    }

    fn pick(&self, ids: &[u32]) -> Result<Vec<&crate::combine::Source>, String> {
        let mut v = Vec::new();
        for id in ids {
            v.extend(self.held.get(id).ok_or("a file is not loaded")?.iter());
        }
        Ok(v)
    }

    /// What a merge of the files `ids` (in that order) would check: JSON with the identity rows, blockers and notes.
    pub fn merge_check(&self, ids: &[u32]) -> Result<String, String> {
        let srcs = self.pick(ids)?;
        if srcs.len() < 2 {
            return Err("choose two or more files".into());
        }
        let c = crate::combine::merge_check(&srcs);
        let j = |v: &[String]| format!("[{}]", v.iter().map(|s| crate::report::jstr(s)).collect::<Vec<_>>().join(","));
        let rows: Vec<String> = c.rows.iter().map(|r| format!("{{\"label\":{},\"values\":{},\"differs\":{}}}", crate::report::jstr(r.label), j(&r.values), r.differs)).collect();
        let names: Vec<String> = srcs.iter().map(|s| s.name.clone()).collect();
        Ok(format!(
            "{{\"names\":{},\"rows\":[{}],\"blockers\":{},\"warnings\":{},\"parts\":{},\"wafers\":{},\"name\":{}}}",
            j(&names),
            rows.join(","),
            j(&c.blockers),
            j(&c.warnings),
            c.parts,
            c.wafers,
            crate::report::jstr(&c.name)
        ))
    }

    pub fn merge(&self, ids: &[u32], to: &str, now: u32, name: &str) -> Result<Made, String> {
        let srcs = self.pick(ids)?;
        let name = if name.is_empty() { None } else { Some(name.to_string()) };
        let out = crate::combine::merge(&srcs, to_format(to), if now == 0 { None } else { Some(now) }, name)?;
        Ok(Made { files: vec![out] })
    }
}
