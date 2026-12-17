//! Change lot and wafer values by record and field name, such as MIR.LOT_ID.
//!
//! The values are checked and written by the record editor (`edit`). They are applied either to the records of a repair,
//! just before its audit record is made, or with `edit_only` to a file as it stands, where every other record is copied
//! byte for byte.

use crate::edit::{add_to_report, change_in, patch, Change, Edit, Note};
use crate::record::{decode, latin1, Order, Rec, Val};
use crate::report::{Action, Report, Severity};
use crate::{atdf, check, stdf, Format};
use std::collections::BTreeMap;

/// The records whose values can be set by name.
pub const RECORDS: [&str; 6] = ["MIR", "MRR", "WIR", "WRR", "WCR", "SDR"];

#[derive(Clone, Debug, PartialEq)]
pub struct Set {
    pub record: String,
    pub field: String,
    pub value: String,
}

#[derive(Clone, Debug, Default)]
pub struct Sets {
    pub list: Vec<Set>,
    /// The wafer the WIR and WRR values are for; needed when a file has more than one.
    pub wafer: Option<String>,
}

fn of_wafer(record: &str) -> bool {
    record == "WIR" || record == "WRR"
}

impl Sets {
    /// Add `RECORD.FIELD=VALUE`. Record and field names are taken in either case.
    pub fn push(&mut self, text: &str) -> Result<(), String> {
        let form = || format!("{text:?} is not RECORD.FIELD=VALUE, such as MIR.LOT_ID=ABC123");
        let (name, value) = text.split_once('=').ok_or_else(form)?;
        let (record, field) = name.split_once('.').ok_or_else(form)?;
        let (record, field) = (record.to_ascii_uppercase(), field.to_ascii_uppercase());
        if !RECORDS.contains(&record.as_str()) {
            return Err(format!("values of {record} cannot be set by name; the records are {}", RECORDS.join(", ")));
        }
        let Some(def) = crate::layout::by_name(&record) else { return Err(form()) };
        if !crate::layout::fields_of(def).iter().any(|f| f.name == field) {
            let names: Vec<&str> = crate::layout::fields_of(def).iter().map(|f| f.name).collect();
            return Err(format!("{record} has no field {field}; its fields are {}", names.join(", ")));
        }
        // WIR and WRR both hold the wafer ID, so the two count as one value.
        let same = |s: &Set| s.field == field && (s.record == record || (field == "WAFER_ID" && of_wafer(&s.record) && of_wafer(&record)));
        if self.list.iter().any(same) {
            return Err(format!("{record}.{field} is set twice"));
        }
        self.list.push(Set { record, field, value: value.to_string() });
        Ok(())
    }

    /// Whether any value is for a wafer's own records.
    pub fn sets_wafer_values(&self) -> bool {
        self.list.iter().any(|s| of_wafer(&s.record))
    }

    /// Whether a wafer ID is being set. One ID cannot be right for several files.
    pub fn sets_wafer_id(&self) -> bool {
        self.list.iter().any(|s| of_wafer(&s.record) && s.field == "WAFER_ID")
    }

    /// The head and part count of the WIR/WRR pair to add: wafer values are given and the file has no wafer records.
    /// `parts` is the number of PRRs on each head.
    fn missing_pair(&self, has_wafer: bool, parts: &BTreeMap<u64, u64>) -> Result<Option<(u64, u64)>, String> {
        if has_wafer || !self.sets_wafer_values() {
            return Ok(None);
        }
        let cannot = |why: &str| Err(format!("the file has no wafer records, and {why}"));
        if self.wafer.is_some() {
            return cannot("--wafer picks one of those it has");
        }
        match parts.iter().collect::<Vec<_>>()[..] {
            [(&head, &n)] => Ok(Some((head, n))),
            [] => cannot("no parts to put on a wafer"),
            _ => cannot("its parts are on several heads, so one WIR/WRR pair cannot hold them"),
        }
    }

    /// The edits that carry these out on a file whose records named in `RECORDS` are `recs`, each with its position.
    fn resolve(&self, recs: &[(usize, Rec)]) -> Result<Vec<Edit>, String> {
        // Each wafer: its WIR and WRR, paired by head in file order.
        struct Wafer {
            head: u64,
            id: String,
            wir: Option<usize>,
            wrr: Option<usize>,
        }
        let mut wafers: Vec<Wafer> = Vec::new();
        for (i, r) in recs {
            let head = r.get("HEAD_NUM").and_then(|v| v.as_u()).unwrap_or(0);
            let id = r.get("WAFER_ID").and_then(|v| v.as_c()).map(latin1).unwrap_or_default();
            if r.is("WIR") {
                wafers.push(Wafer { head, id, wir: Some(*i), wrr: None });
            } else if r.is("WRR") {
                match wafers.iter_mut().rev().find(|w| w.head == head && w.wrr.is_none()) {
                    Some(w) => {
                        w.wrr = Some(*i);
                        if w.id.is_empty() {
                            w.id = id;
                        }
                    }
                    None => wafers.push(Wafer { head, id, wir: None, wrr: Some(*i) }),
                }
            }
        }
        let ids = || {
            let shown: Vec<&str> = wafers.iter().take(30).map(|w| if w.id.is_empty() { "(no ID)" } else { &w.id }).collect();
            format!("{}{}", shown.join(", "), if wafers.len() > 30 { ", ..." } else { "" })
        };

        let chosen: Vec<&Wafer> = match &self.wafer {
            Some(id) => wafers.iter().filter(|w| w.id == *id).collect(),
            None => wafers.iter().collect(),
        };
        let mut edits = Vec::new();
        for s in &self.list {
            let targets: Vec<usize> = if of_wafer(&s.record) {
                if wafers.is_empty() {
                    return Err(format!("{}.{}: the file has no wafer records", s.record, s.field));
                }
                match &self.wafer {
                    Some(id) if chosen.is_empty() => return Err(format!("no wafer has the ID {id:?}; the file has {}", ids())),
                    None if wafers.len() > 1 => return Err(format!("{}.{}: the file has {} wafers; say which with --wafer ID: {}", s.record, s.field, wafers.len(), ids())),
                    _ => {}
                }
                let both = s.field == "WAFER_ID";
                let found: Vec<usize> = chosen
                    .iter()
                    .flat_map(|w| [(w.wir, "WIR"), (w.wrr, "WRR")])
                    .filter(|(_, name)| both || s.record == *name)
                    .filter_map(|(i, _)| i)
                    .collect();
                if found.is_empty() {
                    return Err(format!("{}.{}: the wafer has no {}", s.record, s.field, s.record));
                }
                found
            } else {
                let found: Vec<usize> = recs.iter().filter(|(_, r)| r.is(&s.record)).map(|(i, _)| *i).collect();
                match found.len() {
                    0 => return Err(format!("{}.{}: the file has no {} record", s.record, s.field, s.record)),
                    1 => found,
                    n => return Err(format!("{}.{}: the file has {n} {} records, so which one is meant cannot be told", s.record, s.field, s.record)),
                }
            };
            for index in targets {
                edits.push(Edit { index, field: s.field.clone(), change: Change::Set(s.value.clone()) });
            }
        }
        Ok(edits)
    }
}

fn wanted(r: &Rec) -> bool {
    RECORDS.iter().any(|n| r.is(n))
}

/// When the lot started (MIR) and finished (MRR), 0 where not stated: the times of an added wafer.
#[derive(Clone, Copy)]
struct Times {
    start: u64,
    finish: u64,
}

impl Sets {
    /// The lot's times as they will be written: a value being set, or else the file's.
    fn times<'a>(&self, recs: impl Iterator<Item = &'a Rec> + Clone, order: Order) -> Times {
        let time = |record: &str, field: &str| {
            let set = self.list.iter().find(|s| s.record == record && s.field == field).and_then(|s| crate::time::parse(&s.value).or_else(|| s.value.trim().parse().ok()));
            set.or_else(|| recs.clone().find(|r| r.is(record)).and_then(|r| r.unpacked(order).u(field))).unwrap_or(0)
        };
        Times { start: time("MIR", "START_T"), finish: time("MRR", "FINISH_T") }
    }
}

/// The WIR and WRR that go around the parts of a file with no wafer records, which is one wafer's test: it starts and
/// finishes when the lot did. SITE_GRP 255: not stated.
fn new_pair(head: u64, parts: u64, times: Times) -> [Rec; 2] {
    let mut wir = check::new_wir(head, 255);
    wir.set("START_T", Val::U(times.start));
    let mut wrr = check::new_wrr(head, 255, parts);
    wrr.set("FINISH_T", Val::U(times.finish));
    [wir, wrr]
}

fn report_pair(parts: u64, times: Times, report: &mut Report) {
    let from = |time: u64, field: &str, record: &str| if time == 0 { format!("{field} 0 (missing)") } else { format!("{field} taken from the {record}") };
    for (name, spec, note) in [
        ("WIR", "STDF V4 p.35", format!("WIR added in front of the parts, {}", from(times.start, "START_T", "MIR"))),
        ("WRR", "STDF V4 p.35-37", format!("WRR added after the parts; PART_CNT {parts} counted from the PRRs, other counts missing, {}", from(times.finish, "FINISH_T", "MRR"))),
    ] {
        report.add(Severity::Info, None, name, None, spec, "the file has no wafer records and a wafer value was set", Action::Synthesised, Some(note));
        report.records_synthesised += 1;
    }
}

/// Whether a record is part of testing a part, so that a WIR goes in front of it.
fn of_part(name: &str) -> bool {
    matches!(name, "PIR" | "PRR" | "PTR" | "MPR" | "FTR")
}

/// Set the values on the records of a file being repaired. `format` is the format the file will be written in. A missing
/// WIR/WRR pair is added only if `may_add`.
pub(crate) fn apply(recs: &mut Vec<Rec>, sets: &Sets, order: Order, format: Format, may_add: bool, rep: &mut Report) -> Result<(), String> {
    let mut parts = BTreeMap::new();
    for ((head, _), n) in recs.iter().filter(|r| !r.dead).flat_map(|r| r.prr_tally()) {
        *parts.entry(head).or_insert(0) += n;
    }
    let has_wafer = recs.iter().any(|r| !r.dead && (r.is("WIR") || r.is("WRR")));
    if let (true, Some((head, n))) = (may_add, sets.missing_pair(has_wafer, &parts)?) {
        let times = sets.times(recs.iter().filter(|r| !r.dead), order);
        let [wir, wrr] = new_pair(head, n, times);
        // A stretch of clean parts held as one record counts as the parts it holds.
        let holds_parts = |r: &Rec| r.run.is_some() || of_part(r.kind());
        if let (Some(first), Some(last)) = (recs.iter().position(holds_parts), recs.iter().rposition(holds_parts)) {
            recs.insert(last + 1, wrr);
            recs.insert(first, wir);
            report_pair(n, times, rep);
        }
    }
    let found: Vec<(usize, Rec)> = recs.iter().enumerate().filter(|(_, r)| !r.dead && wanted(r)).map(|(i, r)| (i, r.unpacked(order).into_owned())).collect();
    let mut notes: Vec<(Note, u64)> = Vec::new();
    for e in sets.resolve(&found)? {
        let mut rec = recs[e.index].unpacked(order).into_owned();
        let (old, new) = change_in(&mut rec, &e.field, &e.change, format).map_err(|m| format!("{}.{}: {m}", rec.name(), e.field))?;
        if old == new {
            continue;
        }
        let at = rec.at;
        notes.push((Note { record: rec.name(), field: Some(e.field), old, new, at: (!rec.synthesised).then_some(at), action: Action::Edited, index: 0, old_index: e.index }, at));
        recs[e.index] = rec;
    }
    let notes: Vec<Note> = notes.into_iter().map(|n| n.0).collect();
    add_to_report(&notes, rep);
    Ok(())
}

const REPAIR_FIRST: &str = "leave out --no-repair to repair it";

/// The byte order of an STDF file whose records can all be found from their lengths.
fn framed(data: &[u8]) -> Result<Order, String> {
    let order = match data {
        [2, 0, 0, 10, ..] => Order::Le,
        [0, 2, 0, 10, ..] => Order::Be,
        _ => return Err(format!("the file does not start with a FAR; {REPAIR_FIRST}")),
    };
    let mut pos = 0;
    while pos < data.len() {
        let header = data.get(pos..pos + 4);
        let fits = header.is_some_and(|h| {
            let len = match order {
                Order::Le => u16::from_le_bytes([h[0], h[1]]),
                Order::Be => u16::from_be_bytes([h[0], h[1]]),
            } as usize;
            let known = crate::layout::lookup(h[2], h[3]).is_some() || h[2] >= 180 || h[3] >= 200;
            let fits = known && pos + 4 + len <= data.len();
            pos += 4 + len;
            fits
        });
        if !fits {
            return Err(format!("the records are damaged; {REPAIR_FIRST}"));
        }
    }
    Ok(order)
}

/// The records that can be set, with their positions. A record that does not read cleanly is refused: writing it again
/// would lose what could not be read.
fn read_targets(data: &[u8], format: Format, order: Order) -> Result<(Vec<(usize, Rec)>, u64), String> {
    let mut out = Vec::new();
    let mut count = 0;
    match format {
        Format::Stdf => {
            let (mut pos, mut index) = (0usize, 0usize);
            while pos < data.len() {
                let len = match order {
                    Order::Le => u16::from_le_bytes([data[pos], data[pos + 1]]),
                    Order::Be => u16::from_be_bytes([data[pos], data[pos + 1]]),
                } as usize;
                let (typ, sub) = (data[pos + 2], data[pos + 3]);
                if crate::layout::lookup(typ, sub).is_some_and(|d| RECORDS.contains(&d.name)) {
                    let mut rep = Report::new("", "");
                    let rec = decode(typ, sub, &data[pos + 4..pos + 4 + len], order, pos as u64, &mut rep);
                    if !rep.issues.is_empty() {
                        return Err(format!("the {} does not read cleanly; {REPAIR_FIRST}", rec.name()));
                    }
                    out.push((index, rec));
                }
                pos += 4 + len;
                index += 1;
            }
            count = index as u64;
        }
        Format::Atdf => {
            for (index, (rec, clean, _)) in atdf::records(data).map_err(|e| format!("{e}; {REPAIR_FIRST}"))?.into_iter().enumerate() {
                count += 1;
                if wanted(&rec) {
                    if !clean {
                        return Err(format!("the {} does not read cleanly; {REPAIR_FIRST}", rec.name()));
                    }
                    out.push((index, rec));
                }
            }
        }
    }
    Ok((out, count))
}

/// The file with a WIR/WRR pair around its parts, when the values need one.
fn add_pair(data: &[u8], format: Format, order: Order, sets: &Sets, has_wafer: bool, times: Times, report: &mut Report) -> Result<Option<Vec<u8>>, String> {
    if has_wafer || !sets.sets_wafer_values() {
        return Ok(None);
    }
    let mut parts = BTreeMap::new();
    // Where the first record of the first part starts, and where the last PRR ends.
    let (mut first, mut last) = (None, 0);
    let mut see = |name: &str, head: u64, at: std::ops::Range<usize>| {
        if of_part(name) {
            first.get_or_insert(at.start);
        }
        if name == "PRR" {
            *parts.entry(head).or_insert(0) += 1;
            last = at.end;
        }
    };
    match format {
        Format::Stdf => {
            let mut pos = 0usize;
            while pos < data.len() {
                let len = match order {
                    Order::Le => u16::from_le_bytes([data[pos], data[pos + 1]]),
                    Order::Be => u16::from_be_bytes([data[pos], data[pos + 1]]),
                } as usize;
                let name = crate::layout::lookup(data[pos + 2], data[pos + 3]).map_or("", |d| d.name);
                // HEAD_NUM is the first byte of a PRR.
                let head = data.get(pos + 4).copied().unwrap_or(0) as u64;
                see(name, head, pos..pos + 4 + len);
                pos += 4 + len;
            }
        }
        Format::Atdf => {
            for (rec, _, at) in atdf::records(data)? {
                see(rec.kind(), rec.site_key().0, at);
            }
        }
    }
    let Some((head, n)) = sets.missing_pair(has_wafer, &parts)? else { return Ok(None) };
    let Some(first) = first else { return Ok(None) };
    let bytes = |rec: &Rec| -> Vec<u8> {
        match format {
            Format::Stdf => {
                let mut out = Vec::new();
                let _ = stdf::push_record(&mut out, rec, order);
                out
            }
            Format::Atdf => {
                let mut line = atdf::line_of(rec);
                if data.contains(&b'\r') {
                    line.insert(line.len() - 1, b'\r');
                }
                line
            }
        }
    };
    let [wir, wrr] = new_pair(head, n, times);
    let mut out = data[..first].to_vec();
    out.extend(bytes(&wir));
    out.extend_from_slice(&data[first..last]);
    // The last line of an ATDF file may have no line end.
    if format == Format::Atdf && !out.ends_with(b"\n") {
        out.push(b'\n');
    }
    out.extend(bytes(&wrr));
    out.extend_from_slice(&data[last..]);
    report_pair(n, times, report);
    Ok(Some(out))
}

/// Set the values in a file without repairing it. Every record that is not changed is copied as it is. With `audit` an
/// ATR that names the changed fields is added after the FAR.
pub fn edit_only(name: &str, data: &[u8], format: Option<Format>, sets: &Sets, audit: Option<u32>) -> (Option<Vec<u8>>, Report) {
    let format = format.unwrap_or_else(|| crate::detect_format(data));
    let mut report = Report::new(name, format.label());
    match edited(data, format, sets, audit, &mut report) {
        Ok(out) => (Some(out), report),
        Err(e) => {
            report.fatal = Some(e);
            (None, report)
        }
    }
}

fn edited(data: &[u8], format: Format, sets: &Sets, audit: Option<u32>, report: &mut Report) -> Result<Vec<u8>, String> {
    let order = match format {
        Format::Stdf => framed(data)?,
        Format::Atdf => Order::Le,
    };
    let (mut targets, mut count) = read_targets(data, format, order)?;
    report.records_read = count;
    let has_wafer = targets.iter().any(|(_, r)| r.is("WIR") || r.is("WRR"));
    let times = sets.times(targets.iter().map(|(_, r)| r), order);
    let with_pair = add_pair(data, format, order, sets, has_wafer, times, report)?;
    let data = match &with_pair {
        Some(longer) => {
            (targets, count) = read_targets(longer, format, order)?;
            &longer[..]
        }
        None => data,
    };
    report.records_written = count;
    let edits = sets.resolve(&targets)?;
    let patched = patch(data, format, order, &edits).map_err(|errs| {
        errs.iter().map(|e| if e.field.is_empty() { e.message.clone() } else { format!("{}: {}", e.field, e.message) }).collect::<Vec<_>>().join("; ")
    })?;
    add_to_report(&patched.notes, report);
    let mut out = patched.bytes;
    let changes: Vec<_> = report.issues.iter().filter(|i| i.action.changes_file()).map(|i| (i.action, i.rec.clone(), i.field.clone())).collect();
    let (Some(time), false) = (audit, changes.is_empty()) else { return Ok(out) };

    let mut atr = check::new_rec("ATR");
    atr.set("MOD_TIM", Val::U(time as u64));
    atr.set("CMD_LINE", Val::C(check::audit_line(&check::Options::default().tool_name, &changes).into_bytes()));
    let (mut bytes, after_far) = match format {
        Format::Stdf => {
            let mut bytes = Vec::new();
            stdf::push_record(&mut bytes, &atr, order).map_err(|_| "the audit record is too long".to_string())?;
            (bytes, 6)
        }
        Format::Atdf => {
            let mut bytes = atdf::line_of(&atr);
            if data.contains(&b'\r') {
                bytes.insert(bytes.len() - 1, b'\r');
            }
            (bytes, out.iter().position(|&c| c == b'\n').map(|i| i + 1).ok_or("the file has no line after the FAR")?)
        }
    };
    // The notes' positions are those before the ATR went in: it moves them on by its bytes, or by its one line.
    let grown = match format {
        Format::Stdf => bytes.len() as u64,
        Format::Atdf => 1,
    };
    bytes.extend_from_slice(&out.split_off(after_far));
    out.extend_from_slice(&bytes);
    report.add(Severity::Info, None, "ATR", None, "STDF V4 p.17", "audit trail record added", Action::Synthesised, None);
    report.records_written += 1;
    report.records_synthesised += 1;
    for i in &mut report.issues {
        if i.action == Action::Edited {
            i.at = i.at.map(|at| at + grown);
        }
    }
    Ok(out)
}
