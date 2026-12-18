//! Tables for analysis: the records of a repaired file as CSV, one table each for parts, results, bins, wafers and lots.
//!
//! The rows come from the repaired file, so everything written is valid, and a value the repair wrote (a placeholder, a
//! default, a count it worked out) sits in a row whose `written_by_tool` column says `true`. Nothing is converted: results
//! are as the file stores them, times are the tester's local time with no zone, and a value the spec marks as missing is an
//! empty cell. Rows are written as they are read, so the whole results table is never held in memory.

use crate::check::Options;
use crate::inspect::{index_issues, show};
use crate::record::{Order, Rec, Val};
use crate::time;
use crate::{repair_bytes, Format};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{self, Write};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Table {
    Parts,
    Results,
    Bins,
    Wafers,
    Lots,
}

impl Table {
    pub const ALL: [Table; 5] = [Table::Parts, Table::Results, Table::Bins, Table::Wafers, Table::Lots];

    pub fn name(self) -> &'static str {
        match self {
            Table::Parts => "parts",
            Table::Results => "results",
            Table::Bins => "bins",
            Table::Wafers => "wafers",
            Table::Lots => "lots",
        }
    }

    pub fn from_name(s: &str) -> Option<Table> {
        Table::ALL.into_iter().find(|t| t.name() == s)
    }

    fn slot(self) -> usize {
        self as usize
    }

    /// One line saying what a row is.
    pub fn describe(self) -> &'static str {
        match self {
            Table::Parts => "one row for each part",
            Table::Results => "one row for each test result",
            Table::Bins => "one row for each bin",
            Table::Wafers => "one row for each wafer",
            Table::Lots => "one row for each lot",
        }
    }

    pub fn columns(self) -> &'static [&'static str] {
        match self {
            Table::Parts => &["file", "lot_id", "wafer_id", "head", "site", "part_seq", "part_id", "x", "y", "hard_bin", "soft_bin", "result", "abnormal_end", "part_flg", "num_test", "test_time_ms", "written_by_tool"],
            Table::Results => &["file", "part_seq", "head", "site", "test_num", "test_type", "test_name", "test_text", "result_index", "result", "units", "lo_limit", "hi_limit", "passed", "test_flg", "parm_flg", "result_usable", "written_by_tool"],
            Table::Bins => &["file", "bin_type", "head", "site", "bin_num", "bin_name", "pass_fail", "stated_parts", "counted_parts", "written_by_tool"],
            Table::Wafers => &["file", "lot_id", "wafer_id", "head", "site_group", "start_time", "finish_time", "parts_counted", "good_counted", "parts_stated", "good_stated", "retest_stated", "aborted_stated", "functional_stated", "fabwf_id", "frame_id", "mask_id", "written_by_tool"],
            Table::Lots => &["file", "lot_id", "sublot_id", "part_type", "job_name", "job_rev", "node_name", "tester_type", "operator", "exec_type", "exec_version", "test_code", "test_temp", "setup_time", "start_time", "finish_time", "disposition", "written_by_tool"],
        }
    }
}

/// Where each table goes. A table with no writer is not made at all.
pub struct Outputs<'a> {
    writers: [Option<Box<dyn Write + 'a>>; 5],
    rows: [u64; 5],
    line: String,
}

impl<'a> Outputs<'a> {
    /// Opens a writer for each wanted table with `open`, and writes its header row.
    pub fn new(tables: &[Table], mut open: impl FnMut(Table) -> io::Result<Box<dyn Write + 'a>>) -> io::Result<Outputs<'a>> {
        let mut o = Outputs { writers: [None, None, None, None, None], rows: [0; 5], line: String::new() };
        for &t in tables {
            if o.writers[t.slot()].is_some() {
                continue;
            }
            let mut w = open(t)?;
            let mut head = String::new();
            for (i, c) in t.columns().iter().enumerate() {
                if i > 0 {
                    head.push(',');
                }
                head.push_str(c);
            }
            head.push_str("\r\n");
            w.write_all(head.as_bytes())?;
            o.writers[t.slot()] = Some(w);
        }
        Ok(o)
    }

    fn wants(&self, t: Table) -> bool {
        self.writers[t.slot()].is_some()
    }

    fn row(&mut self, t: Table, cells: &[String]) -> io::Result<()> {
        debug_assert_eq!(cells.len(), t.columns().len(), "{}", t.name());
        let Some(w) = self.writers[t.slot()].as_mut() else { return Ok(()) };
        self.line.clear();
        for (i, c) in cells.iter().enumerate() {
            if i > 0 {
                self.line.push(',');
            }
            cell(&mut self.line, c);
        }
        self.line.push_str("\r\n");
        self.rows[t.slot()] += 1;
        w.write_all(self.line.as_bytes())
    }

    /// Rows written so far to a table.
    pub fn rows(&self, t: Table) -> u64 {
        self.rows[t.slot()]
    }

    pub fn finish(&mut self) -> io::Result<()> {
        for w in self.writers.iter_mut().flatten() {
            w.flush()?;
        }
        Ok(())
    }
}

/// One CSV cell (RFC 4180): quoted when it holds a comma, a quote or a line break.
fn cell(out: &mut String, s: &str) {
    if s.contains([',', '"', '\r', '\n']) {
        out.push('"');
        out.push_str(&s.replace('"', "\"\""));
        out.push('"');
    } else {
        out.push_str(s);
    }
}

// ---- reading values out of records ---------------------------------------------------------------------------------

fn text(r: &Rec, f: &str) -> String {
    r.c(f).map(|b| crate::record::latin1(b).trim().to_string()).unwrap_or_default()
}

fn num(o: Option<u64>) -> String {
    o.map(|v| v.to_string()).unwrap_or_default()
}

fn real(v: f64) -> String {
    if v.is_finite() {
        format!("{}", v as f32)
    } else {
        String::new()
    }
}

/// A value shown the way the spec's type shows it; empty when the field is absent.
fn any(r: &Rec, f: &str) -> String {
    match (r.idx(f), r.get(f)) {
        (Some(i), Some(v)) => show(v, r.fields[i].ty),
        _ => String::new(),
    }
}

/// A U field that holds `missing` when it is not known.
fn known(r: &Rec, f: &str, missing: u64) -> String {
    num(r.u(f).filter(|&v| v != missing))
}

fn signed(r: &Rec, f: &str, missing: i64) -> String {
    r.i(f).filter(|&v| v != missing).map(|v| v.to_string()).unwrap_or_default()
}

fn when(t: Option<u64>) -> String {
    match t {
        Some(t) if t != 0 => time::show(t),
        _ => String::new(),
    }
}

const NOT_STATED: u64 = u32::MAX as u64;

fn stated(r: &Rec, f: &str) -> Option<u64> {
    r.u(f).filter(|&v| v != NOT_STATED)
}

fn flag(b: bool) -> String {
    if b { "true" } else { "false" }.to_string()
}

fn site_group(r: &Rec) -> String {
    known(r, "SITE_GRP", 255)
}

/// Records one at a time in file order, with the stretches the input holds expanded. `f` gets the position, the record and
/// whether the repair created it.
fn walk(recs: &[Rec], data: &[u8], order: Order, mut f: impl FnMut(usize, &Rec, bool) -> io::Result<()>) -> io::Result<()> {
    let mut n = 0usize;
    for r in recs {
        if let Some(run) = &r.run {
            let mut err = None;
            run.for_each(data, order, |x| {
                if err.is_none() {
                    if let Err(e) = f(n, &x.unpacked(order), false) {
                        err = Some(e);
                    }
                }
                n += 1;
            });
            if let Some(e) = err {
                return Err(e);
            }
        } else {
            f(n, &r.unpacked(order), r.synthesised)?;
            n += 1;
        }
    }
    Ok(())
}

struct Wafer {
    id: String,
    head: u64,
    group: String,
    start: String,
    finish: String,
    counted: u64,
    good: u64,
    stated: [Option<u64>; 5],
    extra: [String; 3],
    flagged: bool,
}

struct StatedBin {
    kind: &'static str,
    head: u64,
    site: u64,
    num: u64,
    name: String,
    pf: String,
    count: Option<u64>,
    flagged: bool,
}

#[derive(Default, Clone)]
struct TestDefaults {
    lo: String,
    hi: String,
    units: String,
}

/// Writes the tables for the records of one file. `file` is its number in the input (from 1); `marked` holds the positions of
/// the records the repair wrote values in.
pub fn export_records(recs: &[Rec], data: &[u8], order: Order, marked: &HashSet<usize>, file: usize, out: &mut Outputs) -> io::Result<()> {
    let file_s = file.to_string();
    // The test names come from the TSR, which usually sits at the end of the file, so they are read first.
    let mut names: HashMap<u64, String> = HashMap::new();
    if out.wants(Table::Results) {
        walk(recs, data, order, |_, r, _| {
            if r.is("TSR") {
                if let (Some(n), nm) = (r.u("TEST_NUM"), text(r, "TEST_NAM")) {
                    if !nm.is_empty() {
                        names.entry(n).or_insert(nm);
                    }
                }
            }
            Ok(())
        })?;
    }

    let mut lot = String::new();
    let mut lot_row: Option<Vec<String>> = None;
    let mut lot_flag = false;
    let mut mrr: Option<(String, String, bool)> = None;
    let mut wafers: Vec<Wafer> = Vec::new();
    let mut open_wafer: HashMap<u64, usize> = HashMap::new();
    let mut open_part: HashMap<(u64, u64), (u64, bool)> = HashMap::new();
    let mut parts_seen = 0u64;
    let mut counted: BTreeMap<(&'static str, u64, u64, u64), u64> = BTreeMap::new();
    let mut stated_bins: Vec<StatedBin> = Vec::new();
    let mut defaults: HashMap<u64, TestDefaults> = HashMap::new();

    let emit_wafer = |out: &mut Outputs, w: &Wafer, lot: &str| -> io::Result<()> {
        let s = |i: usize| num(w.stated[i]);
        out.row(Table::Wafers, &[file_s.clone(), lot.to_string(), w.id.clone(), w.head.to_string(), w.group.clone(), w.start.clone(), w.finish.clone(), w.counted.to_string(), w.good.to_string(), s(0), s(1), s(2), s(3), s(4), w.extra[0].clone(), w.extra[1].clone(), w.extra[2].clone(), flag(w.flagged)])
    };

    walk(recs, data, order, |n, r, made| {
        let flagged = made || marked.contains(&n);
        match r.kind() {
            "MIR" => {
                lot = text(r, "LOT_ID");
                lot_flag = flagged;
                lot_row = Some(vec![
                    file_s.clone(), lot.clone(), text(r, "SBLOT_ID"), text(r, "PART_TYP"), text(r, "JOB_NAM"), text(r, "JOB_REV"), text(r, "NODE_NAM"), text(r, "TSTR_TYP"),
                    text(r, "OPER_NAM"), text(r, "EXEC_TYP"), text(r, "EXEC_VER"), text(r, "TEST_COD"), text(r, "TST_TEMP"), when(r.u("SETUP_T")), when(r.u("START_T")), String::new(), String::new(),
                    String::new(),
                ]);
            }
            "MRR" => mrr = Some((when(r.u("FINISH_T")), text(r, "DISP_COD"), flagged)),
            "WIR" => {
                let head = r.u("HEAD_NUM").unwrap_or(0);
                if let Some(i) = open_wafer.remove(&head) {
                    emit_wafer(out, &wafers[i], &lot)?;
                }
                wafers.push(Wafer { id: text(r, "WAFER_ID"), head, group: site_group(r), start: when(r.u("START_T")), finish: String::new(), counted: 0, good: 0, stated: [None; 5], extra: Default::default(), flagged });
                open_wafer.insert(head, wafers.len() - 1);
            }
            "WRR" => {
                let head = r.u("HEAD_NUM").unwrap_or(0);
                if let Some(i) = open_wafer.remove(&head) {
                    let w = &mut wafers[i];
                    w.finish = when(r.u("FINISH_T"));
                    w.stated = [stated(r, "PART_CNT"), stated(r, "GOOD_CNT"), stated(r, "RTST_CNT"), stated(r, "ABRT_CNT"), stated(r, "FUNC_CNT")];
                    w.extra = [text(r, "FABWF_ID"), text(r, "FRAME_ID"), text(r, "MASK_ID")];
                    w.flagged |= flagged;
                    emit_wafer(out, &wafers[i], &lot)?;
                }
            }
            "PIR" => {
                parts_seen += 1;
                open_part.insert(r.site_key(), (parts_seen, flagged));
            }
            "PRR" => {
                let site = r.site_key();
                let (seq, pir_flag) = open_part.remove(&site).map(|(s, f)| (s.to_string(), f)).unwrap_or_default();
                let flg = r.u("PART_FLG").unwrap_or(0);
                let (failed, none) = (flg & 0x08 != 0, flg & 0x10 != 0);
                let wafer = open_wafer.get(&site.0).copied();
                if let Some(i) = wafer {
                    let w = &mut wafers[i];
                    w.counted += 1;
                    if !failed && !none {
                        w.good += 1;
                    }
                }
                let hard = r.u("HARD_BIN");
                if let Some(b) = hard {
                    *counted.entry(("hard", site.0, site.1, b)).or_insert(0) += 1;
                }
                let soft = r.u("SOFT_BIN").filter(|&b| b != 65535);
                if let Some(b) = soft {
                    *counted.entry(("soft", site.0, site.1, b)).or_insert(0) += 1;
                }
                out.row(Table::Parts, &[
                    file_s.clone(), lot.clone(), wafer.map(|i| wafers[i].id.clone()).unwrap_or_default(), site.0.to_string(), site.1.to_string(), seq, text(r, "PART_ID"),
                    signed(r, "X_COORD", -32768), signed(r, "Y_COORD", -32768), num(hard), num(soft),
                    if none { "" } else if failed { "fail" } else { "pass" }.to_string(), flag(flg & 0x04 != 0), flg.to_string(), num(r.u("NUM_TEST")), known(r, "TEST_T", 0),
                    flag(flagged || pir_flag),
                ])?;
            }
            "HBR" | "SBR" => {
                let hard = r.is("HBR");
                let p = if hard { "HBIN" } else { "SBIN" };
                stated_bins.push(StatedBin {
                    kind: if hard { "hard" } else { "soft" },
                    head: r.u("HEAD_NUM").unwrap_or(0),
                    site: r.u("SITE_NUM").unwrap_or(0),
                    num: r.u(&format!("{p}_NUM")).unwrap_or(0),
                    name: text(r, &format!("{p}_NAM")),
                    pf: text(r, &format!("{p}_PF")),
                    count: stated(r, &format!("{p}_CNT")),
                    flagged,
                });
            }
            "PTR" | "MPR" | "FTR" => {
                if !out.wants(Table::Results) {
                    return Ok(());
                }
                let site = r.site_key();
                let num_t = r.u("TEST_NUM").unwrap_or(0);
                let seq = open_part.get(&site).map(|p| p.0.to_string()).unwrap_or_default();
                let pir_flag = open_part.get(&site).map(|p| p.1).unwrap_or(false);
                let tflg = r.u("TEST_FLG").unwrap_or(0);
                let passed = if tflg & 0x40 != 0 || tflg & 0x10 != 0 { "" } else if tflg & 0x80 != 0 { "fail" } else { "pass" };
                let kind = r.kind();
                // Limits and units: a result that leaves them out uses the ones the test's first result stated (STDF V4 p.45).
                let d = defaults.entry(num_t).or_default();
                if kind != "FTR" {
                    let opt = r.u("OPT_FLAG").unwrap_or(255);
                    let lo = r.get("LO_LIMIT").is_some() && opt & 0x50 == 0;
                    let hi = r.get("HI_LIMIT").is_some() && opt & 0xA0 == 0;
                    if lo {
                        d.lo = any(r, "LO_LIMIT");
                    }
                    if hi {
                        d.hi = any(r, "HI_LIMIT");
                    }
                    let u = text(r, "UNITS");
                    if !u.is_empty() {
                        d.units = u;
                    }
                }
                let flagged = flagged || pir_flag;
                // The spec says a result is useful only when TEST_FLG bits 0-5 and PARM_FLG bits 0-2 are all zero (STDF V4 p.47).
                // The value is written as stored either way; this column says whether to use it. An FTR has no value to judge.
                let pflg = r.u("PARM_FLG").unwrap_or(0);
                let usable = if kind == "FTR" { String::new() } else { flag(tflg & 0x3F == 0 && pflg & 0x07 == 0) };
                let results: Vec<String> = match kind {
                    "PTR" => vec![if tflg & 0x12 == 0 { match r.get("RESULT") { Some(Val::R(v)) => real(*v), _ => String::new() } } else { String::new() }],
                    "MPR" => match r.get("RTN_RSLT") {
                        Some(Val::Arr(a)) if !a.is_empty() => a.iter().map(|v| if let Val::R(x) = v { real(*x) } else { String::new() }).collect(),
                        _ => vec![String::new()],
                    },
                    _ => vec![String::new()],
                };
                for (i, res) in results.into_iter().enumerate() {
                    out.row(Table::Results, &[
                        file_s.clone(), seq.clone(), site.0.to_string(), site.1.to_string(), num_t.to_string(), kind.to_string(),
                        names.get(&num_t).cloned().unwrap_or_default(), text(r, "TEST_TXT"), i.to_string(), res, d.units.clone(), d.lo.clone(), d.hi.clone(), passed.to_string(),
                        tflg.to_string(), num(r.u("PARM_FLG")), usable.clone(), flag(flagged),
                    ])?;
                }
            }
            _ => {}
        }
        Ok(())
    })?;

    // Wafers still open when the file ended.
    let mut rest: Vec<usize> = open_wafer.values().copied().collect();
    rest.sort_unstable();
    for i in rest {
        emit_wafer(out, &wafers[i], &lot)?;
    }

    // Bins: what the file states, with what was counted beside it.
    if out.wants(Table::Bins) {
        let all: BTreeMap<(&str, u64), u64> = counted.iter().fold(BTreeMap::new(), |mut m, (k, v)| {
            *m.entry((k.0, k.3)).or_insert(0) += v;
            m
        });
        let mut seen: HashSet<(&str, u64)> = HashSet::new();
        for b in &stated_bins {
            seen.insert((b.kind, b.num));
            let counted_here = if b.head == 255 { all.get(&(b.kind, b.num)).copied() } else { Some(counted.get(&(b.kind, b.head, b.site, b.num)).copied().unwrap_or(0)) };
            out.row(Table::Bins, &[file_s.clone(), b.kind.to_string(), b.head.to_string(), b.site.to_string(), b.num.to_string(), b.name.clone(), b.pf.clone(), num(b.count), num(counted_here), flag(b.flagged)])?;
        }
        for ((kind, head, site, b), n) in &counted {
            if !seen.contains(&(*kind, *b)) {
                out.row(Table::Bins, &[file_s.clone(), kind.to_string(), head.to_string(), site.to_string(), b.to_string(), String::new(), String::new(), String::new(), n.to_string(), "false".into()])?;
            }
        }
    }

    if let Some(mut row) = lot_row {
        if let Some((finish, disp, f)) = mrr {
            row[15] = finish;
            row[16] = disp;
            lot_flag |= f;
        }
        row[17] = flag(lot_flag);
        out.row(Table::Lots, &row)?;
    }
    Ok(())
}

/// What an export of one input made.
pub struct Exported {
    /// Rows written for each table, in `Table::ALL` order.
    pub rows: [u64; 5],
    /// Files found in the input (more than one when files are joined end to end).
    pub files: usize,
    pub exit_code: i32,
    pub fatal: Option<String>,
}

/// Repairs the file with the default options (nothing is changed on disk) and writes its tables.
pub fn export_bytes(name: &str, data: &[u8], format: Option<Format>, out: &mut Outputs) -> Result<Exported, String> {
    let rep = repair_bytes(name, data, format, &Options::default());
    let done = |out: &Outputs, files: usize| Exported { rows: Table::ALL.map(|t| out.rows(t)), files, exit_code: rep.report.exit_code(), fatal: rep.report.fatal.clone() };
    if rep.report.fatal.is_some() {
        return Ok(done(out, 0));
    }
    for (k, group) in rep.groups.iter().enumerate() {
        let (marks, _) = index_issues(group, data, rep.order, &rep.report.issues);
        let marked: HashSet<usize> = marks.iter().map(|m| m.index).collect();
        export_records(group, data, rep.order, &marked, k + 1, out).map_err(|e| format!("cannot write: {e}"))?;
    }
    out.finish().map_err(|e| format!("cannot write: {e}"))?;
    Ok(done(out, rep.groups.len()))
}

#[cfg(test)]
mod tests {
    use super::cell;

    #[test]
    fn cells_are_quoted_only_when_they_need_to_be() {
        let q = |s: &str| {
            let mut o = String::new();
            cell(&mut o, s);
            o
        };
        assert_eq!(q("plain"), "plain");
        assert_eq!(q("a,b"), "\"a,b\"");
        assert_eq!(q("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(q("two\nlines"), "\"two\nlines\"");
        assert_eq!(q(""), "");
    }
}
