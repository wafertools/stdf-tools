//! A read-only summary of a file: what it holds, what it says about itself, and whether it is sound.
//!
//! The counts are measured from the records as read (the input, not the repaired file), one summary for each file when
//! several are joined end to end. The health line comes from the same check the repair uses, so the two never disagree.
//! Nothing here writes or changes a file.

use crate::check::{self, Options};
use crate::record::{Order, Rec};
use crate::report::{jstr, Report, Severity};
use crate::{atdf, stdf, time, Format};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write;

/// A count a file states about itself: this value means "not known" (STDF V4 p.22, p.36).
const NOT_STATED: u64 = u32::MAX as u64;
/// The head number that means "all heads" in a PCR (STDF V4 p.22).
const ALL_HEADS: u64 = 255;
/// SOFT_BIN and similar fields hold this when the value is missing.
const NO_BIN: u64 = 65535;

#[derive(Clone, Debug, Default)]
pub struct WaferRow {
    pub wafer: String,
    pub head: u64,
    pub start: Option<u64>,
    pub finish: Option<u64>,
    /// Parts (PRRs) measured between this wafer's WIR and WRR.
    pub parts: u64,
    pub passed: u64,
    pub failed: u64,
    /// The WRR's own PART_CNT and GOOD_CNT, when it states them.
    pub stated_parts: Option<u64>,
    pub stated_good: Option<u64>,
    /// There was a WIR but no WRR.
    pub unclosed: bool,
}

impl WaferRow {
    pub fn parts_differ(&self) -> bool {
        self.stated_parts.map(|s| s != self.parts).unwrap_or(false)
    }
    pub fn good_differs(&self) -> bool {
        self.stated_good.map(|s| s != self.passed).unwrap_or(false)
    }
}

#[derive(Clone, Debug, Default)]
pub struct BinRow {
    pub number: u64,
    /// Parts measured with this bin.
    pub parts: u64,
    pub name: String,
    /// `P`, `F` or empty.
    pub pass_fail: String,
}

/// Something a file usually holds but does not. The file is valid without it; readers may miss it.
#[derive(Clone, Debug, Default)]
pub struct Usual {
    /// The record it is about.
    pub record: String,
    pub note: String,
    /// `repair --add-summaries` can add it, counted from the file's own records.
    pub can_add: bool,
}

#[derive(Clone, Debug, Default)]
pub struct FileSummary {
    pub lot: String,
    pub sublot: String,
    pub part_type: String,
    pub job: String,
    pub node: String,
    pub tester: String,
    /// "V4" or "V4-2007" (the 2007 additions are present).
    pub version: String,
    pub start: Option<u64>,
    pub finish: Option<u64>,
    pub records: u64,
    /// Records of each type, by name.
    pub counts: BTreeMap<String, u64>,
    pub parts: u64,
    pub passed: u64,
    pub failed: u64,
    /// Completed with no pass/fail indication.
    pub undecided: u64,
    pub abnormal: u64,
    pub heads: BTreeSet<u64>,
    pub sites: BTreeSet<(u64, u64)>,
    pub wafers: Vec<WaferRow>,
    /// Parts that arrived with no open wafer.
    pub parts_outside_wafers: u64,
    pub hard_bins: Vec<BinRow>,
    pub soft_bins: Vec<BinRow>,
    pub tests: u64,
    pub tests_with_limits: u64,
    pub tests_with_units: u64,
    /// PART_CNT and GOOD_CNT from the PCRs: the all-heads PCR if there is one, else the sum of the others.
    pub stated_parts: Option<u64>,
    pub stated_good: Option<u64>,
    pub has_far: bool,
    pub has_mir: bool,
    pub has_mrr: bool,
    /// Parts inside a wafer, and how many of them have no X or Y position.
    pub wafer_parts: u64,
    pub wafer_parts_no_xy: u64,
    /// Records and values a file usually holds but this one does not.
    pub usual_missing: Vec<Usual>,
}

impl FileSummary {
    pub fn parts_differ(&self) -> bool {
        self.stated_parts.map(|s| s != self.parts).unwrap_or(false)
    }
    pub fn good_differs(&self) -> bool {
        self.stated_good.map(|s| s != self.passed).unwrap_or(false)
    }
}

#[derive(Clone, Debug)]
pub struct Summary {
    pub name: String,
    pub format: Format,
    pub size: u64,
    /// `gzip` or `bzip2` when the input was compressed (the size is of the decompressed bytes).
    pub compression: Option<&'static str>,
    pub order: Option<Order>,
    pub files: Vec<FileSummary>,
    pub errors: usize,
    pub warnings: usize,
    /// Errors and warnings that a repair cannot put right; they are counted in `errors` and `warnings` too.
    pub not_repaired: usize,
    /// The commonest defects: record, problem, spec section, how many.
    pub top_defects: Vec<(String, String, String, usize)>,
    pub exit_code: i32,
    pub fatal: Option<String>,
}

/// Accumulates one file's summary while its records go by.
struct Walk {
    f: FileSummary,
    /// The wafer open on each head, as an index into `f.wafers`.
    open: HashMap<u64, usize>,
    tests: HashMap<u64, (bool, bool)>,
    hbr: HashMap<u64, (String, String)>,
    sbr: HashMap<u64, (String, String)>,
    hbin: BTreeMap<u64, u64>,
    sbin: BTreeMap<u64, u64>,
    pcr_all: Option<(u64, Option<u64>)>,
    pcr_sum: (u64, Option<u64>, bool),
}

fn text(r: &Rec, field: &str) -> String {
    r.c(field).map(|b| String::from_utf8_lossy(b).trim().to_string()).unwrap_or_default()
}

fn stated(r: &Rec, field: &str) -> Option<u64> {
    r.u(field).filter(|&v| v != NOT_STATED)
}

fn time_of(r: &Rec, field: &str) -> Option<u64> {
    r.u(field).filter(|&t| t != 0)
}

impl Walk {
    fn new() -> Walk {
        Walk { f: FileSummary::default(), open: HashMap::new(), tests: HashMap::new(), hbr: HashMap::new(), sbr: HashMap::new(), hbin: BTreeMap::new(), sbin: BTreeMap::new(), pcr_all: None, pcr_sum: (0, None, false) }
    }

    fn tally(&mut self, r: &Rec) {
        let name = r.name();
        self.f.records += 1;
        *self.f.counts.entry(name.clone()).or_insert(0) += 1;
        match name.as_str() {
            "FAR" => self.f.has_far = true,
            "MIR" => {
                self.f.has_mir = true;
                self.f.lot = text(r, "LOT_ID");
                self.f.sublot = text(r, "SBLOT_ID");
                self.f.part_type = text(r, "PART_TYP");
                self.f.job = text(r, "JOB_NAM");
                self.f.node = text(r, "NODE_NAM");
                self.f.tester = text(r, "TSTR_TYP");
                self.f.start = time_of(r, "START_T");
            }
            "MRR" => {
                self.f.has_mrr = true;
                self.f.finish = time_of(r, "FINISH_T");
            }
            "PCR" => {
                let parts = r.u("PART_CNT").unwrap_or(0);
                let good = stated(r, "GOOD_CNT");
                if r.u("HEAD_NUM") == Some(ALL_HEADS) {
                    self.pcr_all = Some((parts, good));
                } else {
                    self.pcr_sum.0 += parts;
                    self.pcr_sum.1 = match (self.pcr_sum.2, self.pcr_sum.1, good) {
                        (false, _, g) => g,
                        (true, Some(a), Some(g)) => Some(a + g),
                        _ => None,
                    };
                    self.pcr_sum.2 = true;
                }
            }
            "WIR" => {
                let head = r.u("HEAD_NUM").unwrap_or(0);
                self.f.wafers.push(WaferRow { wafer: text(r, "WAFER_ID"), head, start: time_of(r, "START_T"), unclosed: true, ..WaferRow::default() });
                self.open.insert(head, self.f.wafers.len() - 1);
            }
            "WRR" => {
                let head = r.u("HEAD_NUM").unwrap_or(0);
                if let Some(i) = self.open.remove(&head) {
                    let w = &mut self.f.wafers[i];
                    w.unclosed = false;
                    w.finish = time_of(r, "FINISH_T");
                    w.stated_parts = stated(r, "PART_CNT");
                    w.stated_good = stated(r, "GOOD_CNT");
                }
            }
            "PIR" => {
                let site = r.site_key();
                self.f.heads.insert(site.0);
                self.f.sites.insert(site);
            }
            "PRR" => {
                let site = r.site_key();
                self.f.heads.insert(site.0);
                self.f.sites.insert(site);
                let flg = r.u("PART_FLG").unwrap_or(0);
                let (failed, undecided) = (flg & 0x08 != 0, flg & 0x10 != 0);
                self.f.parts += 1;
                if flg & 0x04 != 0 {
                    self.f.abnormal += 1;
                }
                if undecided {
                    self.f.undecided += 1;
                } else if failed {
                    self.f.failed += 1;
                } else {
                    self.f.passed += 1;
                }
                match self.open.get(&site.0) {
                    Some(&i) => {
                        // X_COORD and Y_COORD hold -32768 when the position is not known (STDF V4 p.41).
                        self.f.wafer_parts += 1;
                        if [r.i("X_COORD"), r.i("Y_COORD")].iter().any(|v| v.map(|v| v == -32768).unwrap_or(true)) {
                            self.f.wafer_parts_no_xy += 1;
                        }
                        let w = &mut self.f.wafers[i];
                        w.parts += 1;
                        if undecided {
                        } else if failed {
                            w.failed += 1;
                        } else {
                            w.passed += 1;
                        }
                    }
                    None => self.f.parts_outside_wafers += 1,
                }
                if let Some(b) = r.u("HARD_BIN") {
                    *self.hbin.entry(b).or_insert(0) += 1;
                }
                if let Some(b) = r.u("SOFT_BIN").filter(|&b| b != NO_BIN) {
                    *self.sbin.entry(b).or_insert(0) += 1;
                }
            }
            "HBR" => {
                if let Some(n) = r.u("HBIN_NUM") {
                    let e = self.hbr.entry(n).or_default();
                    if e.0.is_empty() {
                        e.0 = text(r, "HBIN_NAM");
                    }
                    if e.1.is_empty() {
                        e.1 = text(r, "HBIN_PF");
                    }
                }
            }
            "SBR" => {
                if let Some(n) = r.u("SBIN_NUM") {
                    let e = self.sbr.entry(n).or_default();
                    if e.0.is_empty() {
                        e.0 = text(r, "SBIN_NAM");
                    }
                    if e.1.is_empty() {
                        e.1 = text(r, "SBIN_PF");
                    }
                }
            }
            "PTR" | "MPR" => {
                if let Some(n) = r.u("TEST_NUM") {
                    // A limit counts when the flags do not say it is invalid or absent (STDF V4 p.45-50): bits 4 and 6 for
                    // the low limit, 5 and 7 for the high limit. A test that repeats with default limits is seen once.
                    let opt = r.u("OPT_FLAG").unwrap_or(255);
                    let lo = r.get("LO_LIMIT").is_some() && opt & 0x50 == 0;
                    let hi = r.get("HI_LIMIT").is_some() && opt & 0xA0 == 0;
                    let units = r.c("UNITS").map(|u| !u.is_empty()).unwrap_or(false);
                    let e = self.tests.entry(n).or_insert((false, false));
                    e.0 |= lo || hi;
                    e.1 |= units;
                }
            }
            "FTR" => {
                if let Some(n) = r.u("TEST_NUM") {
                    self.tests.entry(n).or_insert((false, false));
                }
            }
            "VUR" | "PSR" | "NMR" | "CNR" | "SSR" | "CDR" | "STR" => self.f.version = "V4-2007".into(),
            _ => {}
        }
    }

    fn finish(mut self) -> FileSummary {
        if self.f.version.is_empty() {
            self.f.version = "V4".into();
        }
        for &i in self.open.values() {
            self.f.wafers[i].unclosed = true;
        }
        self.f.tests = self.tests.len() as u64;
        self.f.tests_with_limits = self.tests.values().filter(|t| t.0).count() as u64;
        self.f.tests_with_units = self.tests.values().filter(|t| t.1).count() as u64;
        let rows = |measured: &BTreeMap<u64, u64>, names: &HashMap<u64, (String, String)>| -> Vec<BinRow> {
            let mut keys: BTreeSet<u64> = measured.keys().copied().collect();
            keys.extend(names.keys().copied());
            keys.into_iter()
                .map(|k| {
                    let (name, pf) = names.get(&k).cloned().unwrap_or_default();
                    BinRow { number: k, parts: measured.get(&k).copied().unwrap_or(0), name, pass_fail: pf }
                })
                .collect()
        };
        self.f.hard_bins = rows(&self.hbin, &self.hbr);
        self.f.soft_bins = rows(&self.sbin, &self.sbr);
        self.f.usual_missing = usual_missing(&self.f, !self.sbin.is_empty());
        match (self.pcr_all, self.pcr_sum.2) {
            (Some((p, g)), _) => {
                self.f.stated_parts = Some(p);
                self.f.stated_good = g;
            }
            (None, true) => {
                self.f.stated_parts = Some(self.pcr_sum.0);
                self.f.stated_good = self.pcr_sum.1;
            }
            _ => {}
        }
        self.f
    }
}

/// Records and values most files hold, which this one lacks. None of them is required by the spec.
fn usual_missing(f: &FileSummary, soft_bins: bool) -> Vec<Usual> {
    let has = |n: &str| f.counts.contains_key(n);
    let mut out = Vec::new();
    let mut add = |record: &str, note: String, can_add: bool| out.push(Usual { record: record.into(), note, can_add });
    if f.parts > 0 && !has("HBR") {
        add("HBR", "No hard bin summary (HBR). The bin counts here are counted from the parts, and the file does not say which hard bins pass.".into(), true);
    }
    if soft_bins && !has("SBR") {
        add("SBR", "No soft bin summary (SBR). The bin counts here are counted from the parts, and the file does not say which soft bins pass.".into(), true);
    }
    if f.tests > 0 && !has("TSR") {
        add("TSR", "No test summary (TSR). Test names, counts and statistics can only be read from the results of each part.".into(), true);
    }
    if f.parts > 0 && !has("SDR") {
        add("SDR", "No site description (SDR). The file does not say which handler, probe card or load board was used.".into(), false);
    }
    if !f.wafers.is_empty() && !has("WCR") {
        add("WCR", "No wafer configuration (WCR). Wafer size, die size and the direction of X and Y are not stated.".into(), false);
    }
    if f.has_mir && f.lot.is_empty() {
        add("MIR", "The lot ID (LOT_ID) is empty.".into(), false);
    }
    if f.has_mir && f.part_type.is_empty() {
        add("MIR", "The part type (PART_TYP) is empty.".into(), false);
    }
    let no_id = f.wafers.iter().filter(|w| w.wafer.is_empty()).count();
    if no_id > 0 {
        add("WIR", format!("{} of {} wafers have no wafer ID (WAFER_ID).", grouped(no_id as u64), grouped(f.wafers.len() as u64)), false);
    }
    if f.wafer_parts_no_xy > 0 {
        add("PRR", format!("{} of {} parts on wafers have no X and Y position, so they cannot be placed on a wafer map.", grouped(f.wafer_parts_no_xy), grouped(f.wafer_parts)), false);
    }
    out
}

/// One record at a time, including the ones a stretch of the input stands for.
fn each(rec: &Rec, data: &[u8], order: Order, f: &mut impl FnMut(&Rec)) {
    match &rec.run {
        Some(run) => run.for_each(data, order, |r| f(&r.unpacked(order))),
        None => f(&rec.unpacked(order)),
    }
}

fn summarise_records(groups: Vec<Vec<Rec>>, data: &[u8], order: Order) -> Vec<FileSummary> {
    groups
        .into_iter()
        .map(|g| {
            let mut w = Walk::new();
            for rec in &g {
                each(rec, data, order, &mut |r| w.tally(r));
            }
            w.finish()
        })
        .collect()
}

/// Summarise one file's bytes (already decompressed).
pub fn summarise_bytes(name: &str, data: &[u8], format: Option<Format>, compression: Option<&'static str>) -> Summary {
    let format = format.unwrap_or_else(|| crate::detect_format(data));
    // The health comes from the repair's own checks, so the summary and the repair report agree. This reads the input a
    // second time; the repair's records are not used because they are the repaired ones, not the file as it is.
    let health: Report = crate::repair_bytes(name, data, Some(format), &Options::default()).report;
    let mut s = Summary {
        name: name.to_string(),
        format,
        size: data.len() as u64,
        compression,
        order: None,
        files: Vec::new(),
        errors: health.count(Severity::Error),
        warnings: health.count(Severity::Warning),
        not_repaired: health.not_repaired(),
        top_defects: Vec::new(),
        exit_code: health.exit_code(),
        fatal: health.fatal.clone(),
    };
    let mut groups: BTreeMap<(String, String, String), usize> = BTreeMap::new();
    for i in health.issues.iter().filter(|i| i.severity != Severity::Info) {
        *groups.entry((i.rec.clone(), i.problem.clone(), i.spec.clone())).or_insert(0) += 1;
    }
    let mut top: Vec<_> = groups.into_iter().map(|((r, p, sp), n)| (r, p, sp, n)).collect();
    top.sort_by(|a, b| b.3.cmp(&a.3).then(a.0.cmp(&b.0)));
    top.truncate(5);
    s.top_defects = top;
    if s.fatal.is_some() {
        return s;
    }
    let mut scratch = Report::new(name, format.label());
    let parsed = match format {
        Format::Stdf => stdf::parse_with(data, true, &mut scratch).map(|p| (p.recs, p.order)),
        Format::Atdf => atdf::parse_with(data, true, &mut scratch).map(|p| (p.recs, p.order)),
    };
    match parsed {
        Err(e) => s.fatal = Some(e),
        Ok((recs, order)) => {
            s.order = Some(order);
            let groups = check::split_streams(recs, &mut scratch);
            s.files = summarise_records(groups, data, order);
        }
    }
    s
}

// ---- text ---------------------------------------------------------------------------------------------------------------

fn when(t: Option<u64>) -> String {
    t.map(time::show).unwrap_or_else(|| "-".into())
}

fn grouped(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn pct(part: u64, whole: u64) -> String {
    if whole == 0 {
        "-".into()
    } else {
        format!("{:.1}%", part as f64 * 100.0 / whole as f64)
    }
}

const MAX_WAFER_ROWS: usize = 50;
const MAX_BIN_ROWS: usize = 40;

fn bins(o: &mut String, title: &str, rows: &[BinRow]) {
    if rows.is_empty() {
        return;
    }
    let _ = writeln!(o, "  {title}");
    for b in rows.iter().take(MAX_BIN_ROWS) {
        let _ = writeln!(o, "    {:>6}  {:>10} parts  {:<2} {}", b.number, grouped(b.parts), b.pass_fail, b.name);
    }
    if rows.len() > MAX_BIN_ROWS {
        let _ = writeln!(o, "    and {} more (use --json for all)", rows.len() - MAX_BIN_ROWS);
    }
}

fn file_text(o: &mut String, f: &FileSummary, format: Format) {
    let _ = writeln!(o, "  lot {}{}  part type {}  job {}", if f.lot.is_empty() { "-" } else { &f.lot }, if f.sublot.is_empty() { String::new() } else { format!(" (sublot {})", f.sublot) }, if f.part_type.is_empty() { "-" } else { &f.part_type }, if f.job.is_empty() { "-" } else { &f.job });
    let _ = writeln!(o, "  tester {} ({})  {} {}", if f.tester.is_empty() { "-" } else { &f.tester }, if f.node.is_empty() { "-" } else { &f.node }, format.label(), f.version);
    let _ = writeln!(o, "  start {}  finish {}  (tester local time)", when(f.start), when(f.finish));
    let _ = writeln!(o, "  {} records, {} parts on {} head(s) and {} site(s)", grouped(f.records), grouped(f.parts), f.heads.len(), f.sites.len());
    let _ = writeln!(o, "  good {} ({}), failed {}, no pass/fail {}, ended abnormally {}", grouped(f.passed), pct(f.passed, f.parts), grouped(f.failed), grouped(f.undecided), grouped(f.abnormal));
    if let Some(p) = f.stated_parts {
        let flag = if f.parts_differ() { "  DIFFERS" } else { "" };
        let _ = writeln!(o, "  PCR states {} parts, {} measured from the PRRs{flag}", grouped(p), grouped(f.parts));
    } else if f.parts > 0 {
        let _ = writeln!(o, "  no PCR: the file does not state its part count ({} measured)", grouped(f.parts));
    }
    if let Some(g) = f.stated_good {
        let flag = if f.good_differs() { "  DIFFERS" } else { "" };
        let _ = writeln!(o, "  PCR states {} good, {} measured{flag}", grouped(g), grouped(f.passed));
    }
    let _ = writeln!(o, "  tests {} ({} with limits, {} with units)", grouped(f.tests), grouped(f.tests_with_limits), grouped(f.tests_with_units));
    let mut c: Vec<_> = f.counts.iter().collect();
    c.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    let line = c.iter().map(|(k, v)| format!("{k} {}", grouped(**v))).collect::<Vec<_>>().join(", ");
    let _ = writeln!(o, "  records: {line}");
    if !f.wafers.is_empty() {
        let _ = writeln!(o, "  wafers ({})", f.wafers.len());
        let _ = writeln!(o, "    {:<16} {:>4} {:>9} {:>9} {:>9}  {:<19}  notes", "wafer", "head", "parts", "good", "stated", "start");
        for w in f.wafers.iter().take(MAX_WAFER_ROWS) {
            let mut notes = Vec::new();
            if w.unclosed {
                notes.push("no WRR");
            }
            if w.parts_differ() {
                notes.push("part count differs");
            }
            if w.good_differs() {
                notes.push("good count differs");
            }
            let _ = writeln!(o, "    {:<16} {:>4} {:>9} {:>9} {:>9}  {:<19}  {}", if w.wafer.is_empty() { "-" } else { &w.wafer }, w.head, grouped(w.parts), grouped(w.passed), w.stated_parts.map(grouped).unwrap_or_else(|| "-".into()), when(w.start), notes.join(", "));
        }
        if f.wafers.len() > MAX_WAFER_ROWS {
            let _ = writeln!(o, "    and {} more (use --json for all)", f.wafers.len() - MAX_WAFER_ROWS);
        }
    }
    if f.parts_outside_wafers > 0 && !f.wafers.is_empty() {
        let _ = writeln!(o, "  {} parts are outside any wafer", grouped(f.parts_outside_wafers));
    }
    bins(o, "hard bins", &f.hard_bins);
    bins(o, "soft bins", &f.soft_bins);
    if !f.usual_missing.is_empty() {
        let _ = writeln!(o, "  usually present, missing here (the file is valid without them)");
        for u in &f.usual_missing {
            let _ = writeln!(o, "    {}{}", u.note, if u.can_add { " Can be added." } else { "" });
        }
        let can: Vec<&str> = f.usual_missing.iter().filter(|u| u.can_add).map(|u| u.record.as_str()).collect();
        if !can.is_empty() {
            let _ = writeln!(o, "    stdf-tools repair --add-summaries adds the {}, counted from the file's own records.", list(&can));
        }
    }
}

/// "A", "A and B", "A, B and C".
fn list(items: &[&str]) -> String {
    match items {
        [] => String::new(),
        [a] => a.to_string(),
        _ => format!("{} and {}", items[..items.len() - 1].join(", "), items[items.len() - 1]),
    }
}

impl Summary {
    pub fn to_text(&self) -> String {
        let mut o = String::new();
        let order = match self.order {
            Some(Order::Le) => ", little-endian",
            Some(Order::Be) => ", big-endian",
            None => "",
        };
        let comp = self.compression.map(|c| format!(", {c} compressed"));
        let _ = writeln!(o, "{}: {}{order}, {} bytes{}", self.name, self.format.label(), grouped(self.size), comp.unwrap_or_default());
        let health = match self.exit_code {
            0 => "clean".to_string(),
            1 if self.not_repaired > 0 => format!("not fully repairable: {} error(s), {} warning(s), {} of them cannot be repaired", self.errors, self.warnings, self.not_repaired),
            1 => format!("repairable: {} error(s), {} warning(s)", self.errors, self.warnings),
            _ => format!("unrecoverable: {}", self.fatal.clone().unwrap_or_default()),
        };
        let _ = writeln!(o, "health: {health} (exit code {})", self.exit_code);
        for (rec, problem, spec, n) in &self.top_defects {
            let _ = writeln!(o, "  {n}x {rec}: {problem} [{spec}]");
        }
        let next = match self.exit_code {
            0 => "ready to open in tsmap",
            1 if self.not_repaired == 0 => "run stdf-tools on it before opening it in tsmap",
            1 if self.not_repaired < self.errors + self.warnings => "run stdf-tools on it, then correct what is left: the specification does not say what the right value is",
            1 => "correct the value by hand (in stdf-tools: Records, Edit): the specification does not say what it should be",
            _ => "check the source of the file; it cannot be read",
        };
        let _ = writeln!(o, "next: {next}");
        if self.files.len() > 1 {
            let _ = writeln!(o, "the input holds {} files joined end to end", self.files.len());
        }
        for (i, f) in self.files.iter().enumerate() {
            if self.files.len() > 1 {
                let _ = writeln!(o, "\nfile {} of {}", i + 1, self.files.len());
            } else {
                let _ = writeln!(o);
            }
            file_text(&mut o, f, self.format);
        }
        o
    }

    pub fn to_json(&self) -> String {
        let mut o = String::new();
        let opt = |t: Option<u64>| t.map(|v| v.to_string()).unwrap_or_else(|| "null".into());
        let _ = write!(o, "{{\"file\":{},\"format\":{},\"bytes\":{},\"compression\":{},\"byte_order\":{},\"exit_code\":{},\"errors\":{},\"warnings\":{},\"not_repaired\":{},\"fatal\":{},", jstr(&self.name), jstr(self.format.label()), self.size, self.compression.map(jstr).unwrap_or_else(|| "null".into()), match self.order { Some(Order::Le) => "\"little\"", Some(Order::Be) => "\"big\"", None => "null" }, self.exit_code, self.errors, self.warnings, self.not_repaired, self.fatal.as_deref().map(jstr).unwrap_or_else(|| "null".into()));
        o.push_str("\"top_defects\":[");
        for (i, (r, p, s, n)) in self.top_defects.iter().enumerate() {
            if i > 0 {
                o.push(',');
            }
            let _ = write!(o, "{{\"record\":{},\"problem\":{},\"spec\":{},\"count\":{n}}}", jstr(r), jstr(p), jstr(s));
        }
        o.push_str("],\"files\":[");
        for (i, f) in self.files.iter().enumerate() {
            if i > 0 {
                o.push(',');
            }
            let _ = write!(o, "{{\"lot\":{},\"sublot\":{},\"part_type\":{},\"job\":{},\"node\":{},\"tester\":{},\"version\":{},\"start\":{},\"finish\":{},\"records\":{},\"parts\":{},\"passed\":{},\"failed\":{},\"no_pass_fail\":{},\"abnormal\":{},\"heads\":{},\"sites\":{},\"parts_outside_wafers\":{},\"stated_parts\":{},\"stated_good\":{},\"parts_differ\":{},\"good_differs\":{},\"tests\":{},\"tests_with_limits\":{},\"tests_with_units\":{},", jstr(&f.lot), jstr(&f.sublot), jstr(&f.part_type), jstr(&f.job), jstr(&f.node), jstr(&f.tester), jstr(&f.version), opt(f.start), opt(f.finish), f.records, f.parts, f.passed, f.failed, f.undecided, f.abnormal, f.heads.len(), f.sites.len(), f.parts_outside_wafers, opt(f.stated_parts), opt(f.stated_good), f.parts_differ(), f.good_differs(), f.tests, f.tests_with_limits, f.tests_with_units);
            o.push_str("\"record_counts\":{");
            for (k, (name, n)) in f.counts.iter().enumerate() {
                if k > 0 {
                    o.push(',');
                }
                let _ = write!(o, "{}:{n}", jstr(name));
            }
            o.push_str("},\"wafers\":[");
            for (k, w) in f.wafers.iter().enumerate() {
                if k > 0 {
                    o.push(',');
                }
                let _ = write!(o, "{{\"wafer\":{},\"head\":{},\"start\":{},\"finish\":{},\"parts\":{},\"passed\":{},\"failed\":{},\"stated_parts\":{},\"stated_good\":{},\"unclosed\":{},\"parts_differ\":{},\"good_differs\":{}}}", jstr(&w.wafer), w.head, opt(w.start), opt(w.finish), w.parts, w.passed, w.failed, opt(w.stated_parts), opt(w.stated_good), w.unclosed, w.parts_differ(), w.good_differs());
            }
            for (title, rows) in [("hard_bins", &f.hard_bins), ("soft_bins", &f.soft_bins)] {
                let _ = write!(o, "],\"{title}\":[");
                for (k, b) in rows.iter().enumerate() {
                    if k > 0 {
                        o.push(',');
                    }
                    let _ = write!(o, "{{\"number\":{},\"parts\":{},\"name\":{},\"pass_fail\":{}}}", b.number, b.parts, jstr(&b.name), jstr(&b.pass_fail));
                }
            }
            o.push_str("],\"usual_missing\":[");
            for (k, u) in f.usual_missing.iter().enumerate() {
                if k > 0 {
                    o.push(',');
                }
                let _ = write!(o, "{{\"record\":{},\"note\":{},\"can_add\":{}}}", jstr(&u.record), jstr(&u.note), u.can_add);
            }
            o.push_str("]}");
        }
        o.push_str("]}\n");
        o
    }
}
