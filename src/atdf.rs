//! ATDF (ASCII Test Data Format): reading it into the same record model as STDF, and writing that model back out.
//!
//! Written from `specs/ATDF-spec.pdf` (V5.00.00). ATDF field order differs from STDF, several STDF fields are folded into
//! letter flags, and times are text, so each record carries its own field table. Reading an ATDF file into the STDF
//! model is also the ATDF to STDF conversion; writing the model is STDF to ATDF.
//!
//! Page references ("ATDF p.2-6") are the spec's own page numbers.

use crate::layout::{by_name, RecDef, Ty};
use crate::atdf_view::{self, ALARMS, COMPARE, PASS_FAIL};
use crate::record::{Order, Rec, RunInfo, Val};
use crate::report::{Action, Report, Severity};

/// How an ATDF field's text maps to the STDF value.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum K {
    Int,
    Float,
    Time,
    Text,
    /// Truncated to its first character on conversion to STDF.
    Chr,
    Hex,
    IntList,
    /// Head or site number: empty means "all sites" (255) in records that summarise.
    All,
}

impl K {
    /// What a field of this kind takes, in words.
    pub(crate) fn hint(self) -> &'static str {
        match self {
            Int => "whole number, or blank",
            All => "whole number, or blank for all",
            Float => "number, or blank",
            Time => "date and time as hh:mm:ss DD-MMM-YYYY",
            Text => "text, or blank",
            Chr => "one character, or blank",
            Hex => "hexadecimal digits, or blank",
            IntList => "whole numbers separated by commas, or blank",
        }
    }
}

pub(crate) struct AF {
    pub(crate) atdf: &'static str,
    pub(crate) stdf: &'static str,
    pub(crate) kind: K,
    req: bool,
}

const fn af(atdf: &'static str, stdf: &'static str, kind: K, req: bool) -> AF {
    AF { atdf, stdf, kind, req }
}

use K::*;

/// Records that map field for field. PRR, PTR, MPR, FTR, PLR, GDR, FAR and TSR's flags are handled in code.
pub(crate) static SIMPLE: &[(&str, &str, &[AF])] = &[
    ("ATR", "ATDF p.2-5", &[af("Modification Timestamp", "MOD_TIM", Time, false), af("Command Line", "CMD_LINE", Text, false)]),
    (
        "MIR",
        "ATDF p.2-6 to 2-9",
        &[
            af("Lot ID", "LOT_ID", Text, true),
            af("Part Type", "PART_TYP", Text, true),
            af("Job Name", "JOB_NAM", Text, true),
            af("Node ID", "NODE_NAM", Text, true),
            af("Tester Type", "TSTR_TYP", Text, true),
            af("Setup Time", "SETUP_T", Time, true),
            af("Start Time", "START_T", Time, true),
            af("Operator Name", "OPER_NAM", Text, true),
            af("Test Mode", "MODE_COD", Chr, true),
            af("Station Number", "STAT_NUM", Int, true),
            af("Sublot ID", "SBLOT_ID", Text, false),
            af("Test Code", "TEST_COD", Text, false),
            af("Retest Code", "RTST_COD", Chr, false),
            af("Job Rev", "JOB_REV", Text, false),
            af("Executive Type", "EXEC_TYP", Text, false),
            af("Exec Version", "EXEC_VER", Text, false),
            af("Protect Code", "PROT_COD", Chr, false),
            af("Command Mode", "CMOD_COD", Chr, false),
            af("Burn-in Time", "BURN_TIM", Int, false),
            af("Test Temp", "TST_TEMP", Text, false),
            af("User Text", "USER_TXT", Text, false),
            af("Auxiliary File", "AUX_FILE", Text, false),
            af("Package Type", "PKG_TYP", Text, false),
            af("Family ID", "FAMLY_ID", Text, false),
            af("Date Code", "DATE_COD", Text, false),
            af("Facility ID", "FACIL_ID", Text, false),
            af("Floor ID", "FLOOR_ID", Text, false),
            af("Process ID", "PROC_ID", Text, false),
            af("Operation Freq", "OPER_FRQ", Text, false),
            af("Spec Name", "SPEC_NAM", Text, false),
            af("Spec Version", "SPEC_VER", Text, false),
            af("Flow ID", "FLOW_ID", Text, false),
            af("Setup ID", "SETUP_ID", Text, false),
            af("Design Rev", "DSGN_REV", Text, false),
            af("Eng. Lot ID", "ENG_ID", Text, false),
            af("ROM Code ID", "ROM_COD", Text, false),
            af("Serial number", "SERL_NUM", Text, false),
            af("Super Name", "SUPR_NAM", Text, false),
        ],
    ),
    (
        "MRR",
        "ATDF p.2-10",
        &[
            af("Finish Time", "FINISH_T", Time, true),
            af("Disposition", "DISP_COD", Chr, false),
            af("User Descrip", "USR_DESC", Text, false),
            af("Exec Descrip", "EXC_DESC", Text, false),
        ],
    ),
    (
        "PCR",
        "ATDF p.2-11",
        &[
            af("Head Number", "HEAD_NUM", All, false),
            af("Site Number", "SITE_NUM", All, false),
            af("Part Count", "PART_CNT", Int, true),
            af("Retest Count", "RTST_CNT", Int, false),
            af("Abort Count", "ABRT_CNT", Int, false),
            af("Good Count", "GOOD_CNT", Int, false),
            af("Funct. Count", "FUNC_CNT", Int, false),
        ],
    ),
    (
        "HBR",
        "ATDF p.2-12",
        &[
            af("Head Number", "HEAD_NUM", All, false),
            af("Site Number", "SITE_NUM", All, false),
            af("Bin Number", "HBIN_NUM", Int, true),
            af("Bin Count", "HBIN_CNT", Int, true),
            af("Pass or Fail", "HBIN_PF", Chr, false),
            af("Bin Name", "HBIN_NAM", Text, false),
        ],
    ),
    (
        "SBR",
        "ATDF p.2-14",
        &[
            af("Head Number", "HEAD_NUM", All, false),
            af("Site Number", "SITE_NUM", All, false),
            af("Bin Number", "SBIN_NUM", Int, true),
            af("Bin Count", "SBIN_CNT", Int, true),
            af("Pass or Fail", "SBIN_PF", Chr, false),
            af("Bin Name", "SBIN_NAM", Text, false),
        ],
    ),
    (
        "PMR",
        "ATDF p.2-15",
        &[
            af("PMR Index", "PMR_INDX", Int, true),
            af("Channel Type", "CHAN_TYP", Int, false),
            af("Channel Name", "CHAN_NAM", Text, false),
            af("Pin Name", "PHY_NAM", Text, false),
            af("Logical Name", "LOG_NAM", Text, false),
            af("Head Number", "HEAD_NUM", Int, false),
            af("Site Number", "SITE_NUM", Int, false),
        ],
    ),
    (
        "PGR",
        "ATDF p.2-17",
        &[af("Group Index", "GRP_INDX", Int, true), af("Group Name", "GRP_NAM", Text, false), af("Index Array", "PMR_INDX", IntList, false)],
    ),
    ("RDR", "ATDF p.2-21", &[af("Retest bins", "RTST_BIN", IntList, false)]),
    (
        "SDR",
        "ATDF p.2-22",
        &[
            af("Head Number", "HEAD_NUM", Int, true),
            af("Site Group", "SITE_GRP", Int, true),
            af("Site Array", "SITE_NUM", IntList, true),
            af("Handler Type", "HAND_TYP", Text, false),
            af("Handler ID", "HAND_ID", Text, false),
            af("Card Type", "CARD_TYP", Text, false),
            af("Card ID", "CARD_ID", Text, false),
            af("Load Type", "LOAD_TYP", Text, false),
            af("Load ID", "LOAD_ID", Text, false),
            af("DIB Type", "DIB_TYP", Text, false),
            af("DIB ID", "DIB_ID", Text, false),
            af("Cable Type", "CABL_TYP", Text, false),
            af("Cable ID", "CABL_ID", Text, false),
            af("Contactor Type", "CONT_TYP", Text, false),
            af("Contactor ID", "CONT_ID", Text, false),
            af("Laser Type", "LASR_TYP", Text, false),
            af("Laser ID", "LASR_ID", Text, false),
            af("Extra Type", "EXTR_TYP", Text, false),
            af("Extra ID", "EXTR_ID", Text, false),
        ],
    ),
    (
        "WIR",
        "ATDF p.2-24",
        &[
            af("Head Number", "HEAD_NUM", Int, true),
            af("Start Time", "START_T", Time, true),
            af("Site Group", "SITE_GRP", Int, false),
            af("Wafer ID", "WAFER_ID", Text, false),
        ],
    ),
    (
        "WRR",
        "ATDF p.2-25 to 2-26",
        &[
            af("Head Number", "HEAD_NUM", Int, true),
            af("Finish Time", "FINISH_T", Time, true),
            af("Part Count", "PART_CNT", Int, true),
            af("Wafer ID", "WAFER_ID", Text, false),
            af("Site Group", "SITE_GRP", Int, false),
            af("Retest Count", "RTST_CNT", Int, false),
            af("Abort Count", "ABRT_CNT", Int, false),
            af("Good Count", "GOOD_CNT", Int, false),
            af("Funct. Count", "FUNC_CNT", Int, false),
            af("Fab Wafer ID", "FABWF_ID", Text, false),
            af("Frame ID", "FRAME_ID", Text, false),
            af("Mask ID", "MASK_ID", Text, false),
            af("User Descrip", "USR_DESC", Text, false),
            af("Exec Descrip", "EXC_DESC", Text, false),
        ],
    ),
    (
        "WCR",
        "ATDF p.2-27 to 2-28",
        &[
            af("Wafer Flat", "WF_FLAT", Chr, false),
            af("Positive X", "POS_X", Chr, false),
            af("Positive Y", "POS_Y", Chr, false),
            af("Wafer Size", "WAFR_SIZ", Float, false),
            af("Die Height", "DIE_HT", Float, false),
            af("Die Width", "DIE_WID", Float, false),
            af("Wafer Units", "WF_UNITS", Int, false),
            af("Center X", "CENTER_X", Int, false),
            af("Center Y", "CENTER_Y", Int, false),
        ],
    ),
    ("PIR", "ATDF p.2-29", &[af("Head Number", "HEAD_NUM", Int, true), af("Site Number", "SITE_NUM", Int, true)]),
    ("BPS", "ATDF p.2-48", &[af("Sequencer Name", "SEQ_NAME", Text, false)]),
    ("EPS", "ATDF p.2-49", &[]),
    ("DTR", "ATDF p.2-52", &[af("Text Data", "TEXT_DAT", Text, true)]),
];

/// Page references for the records handled in code.
fn spec_of(name: &str) -> &'static str {
    match name {
        "FAR" => "ATDF p.2-4",
        "PRR" => "ATDF p.2-30 to 2-31",
        "TSR" => "ATDF p.2-32 to 2-33",
        "PTR" => "ATDF p.2-34 to 2-37",
        "MPR" => "ATDF p.2-38 to 2-41",
        "FTR" => "ATDF p.2-42 to 2-47",
        "PLR" => "ATDF p.2-18 to 2-20",
        "GDR" => "ATDF p.2-50 to 2-51",
        n => SIMPLE.iter().find(|s| s.0 == n).map(|s| s.1).unwrap_or("ATDF p.1-4"),
    }
}

pub struct Parsed {
    pub recs: Vec<Rec>,
    pub order: Order,
}

// ---- dates -------------------------------------------------------------------------------------------------------------

const MONTHS: [&str; 12] = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"];

pub(crate) fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

pub(crate) fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// `hh:mm:ss DD-MMM-YYYY` to seconds since 1 January 1970. The STDF time is "in the local time zone", so no zone is applied.
pub(crate) fn parse_time(s: &str) -> Option<u32> {
    let (t, d) = s.trim().split_once(' ')?;
    let mut tp = t.split(':');
    let (h, mi, se) = (tp.next()?.parse::<i64>().ok()?, tp.next()?.parse::<i64>().ok()?, tp.next()?.parse::<i64>().ok()?);
    if tp.next().is_some() {
        return None;
    }
    let mut dp = d.trim().split('-');
    let day = dp.next()?.parse::<i64>().ok()?;
    let mname = dp.next()?;
    let mon = MONTHS.iter().position(|m| m.eq_ignore_ascii_case(mname))? as i64 + 1;
    let year = dp.next()?.parse::<i64>().ok()?;
    if dp.next().is_some() {
        return None;
    }
    crate::time::seconds(year, mon, day, h, mi, se).map(|t| t as u32)
}

fn format_time(t: u32) -> String {
    let days = (t / 86400) as i64;
    let rem = t % 86400;
    let (y, m, d) = civil_from_days(days);
    format!("{}:{:02}:{:02} {}-{}-{}", rem / 3600, rem % 3600 / 60, rem % 60, d, MONTHS[(m - 1) as usize], y)
}

// ---- reading -----------------------------------------------------------------------------------------------------------

/// Reads logical records from the text without copying the whole file: a line that starts with a space continues the
/// previous record (ATDF p.1-5), and a record ends at CR, LF or CRLF (ATDF p.1-4).
struct Logical<'a> {
    d: &'a [u8],
    pos: usize,
    line: u64,
}

struct Item {
    /// 1-based number of the record's first line.
    line: u64,
    start: usize,
    end: usize,
    text: String,
    /// The record continues on following lines (ATDF p.1-5).
    continued: bool,
}

impl<'a> Logical<'a> {
    fn new(d: &'a [u8], pos: usize, line: u64) -> Self {
        Logical { d, pos, line }
    }

    /// The next physical line: its text range and where the next one starts.
    fn physical(&mut self) -> Option<(usize, usize, usize)> {
        if self.pos >= self.d.len() {
            return None;
        }
        let start = self.pos;
        let mut i = start;
        while i < self.d.len() && self.d[i] != b'\n' && self.d[i] != b'\r' {
            i += 1;
        }
        let text_end = i;
        if i < self.d.len() {
            if self.d[i] == b'\r' && self.d.get(i + 1) == Some(&b'\n') {
                i += 2;
            } else {
                i += 1;
            }
        }
        Some((start, text_end, i))
    }
}

impl Iterator for Logical<'_> {
    type Item = Item;
    fn next(&mut self) -> Option<Item> {
        let mut cur: Option<Item> = None;
        loop {
            let save = (self.pos, self.line);
            let Some((s, e, next)) = self.physical() else { break };
            let line_no = self.line + 1;
            if s == e {
                // An empty line: skipped.
                self.pos = next;
                self.line += 1;
                if cur.is_some() {
                    cur.as_mut().unwrap().end = next;
                }
                continue;
            }
            let starts_space = self.d[s] == b' ';
            match (&mut cur, starts_space) {
                (Some(c), true) => {
                    c.text.extend(self.d[s + 1..e].iter().map(|&b| b as char));
                    c.end = next;
                    c.continued = true;
                }
                (Some(_), false) => {
                    // This line starts the next record: leave it for the next call.
                    self.pos = save.0;
                    self.line = save.1;
                    break;
                }
                (None, _) => {
                    cur = Some(Item { line: line_no, start: s, end: next, text: self.d[s..e].iter().map(|&b| b as char).collect(), continued: false });
                }
            }
            self.pos = next;
            self.line += 1;
        }
        cur
    }
}

fn width_ok(ty: Ty, v: i128) -> bool {
    match ty {
        Ty::U1 | Ty::B1 => (0..=255).contains(&v),
        Ty::U2 => (0..=65535).contains(&v),
        Ty::U4 => (0..=u32::MAX as i128).contains(&v),
        Ty::I1 => (-128..=127).contains(&v),
        Ty::I2 => (-32768..=32767).contains(&v),
        Ty::I4 => (i32::MIN as i128..=i32::MAX as i128).contains(&v),
        _ => true,
    }
}

fn num_val(ty: Ty, v: i128) -> Val {
    match ty {
        Ty::I1 | Ty::I2 | Ty::I4 => Val::I(v as i64),
        Ty::B1 => Val::B(vec![v as u8]),
        _ => Val::U(v as u64),
    }
}

struct Ctx<'a> {
    rep: &'a mut Report,
    line: u64,
    rec: &'static str,
    spec: &'static str,
    changed: bool,
}

impl Ctx<'_> {
    fn err(&mut self, sev: Severity, field: &str, problem: String, act: Action, detail: Option<String>) {
        self.rep.add(sev, Some(self.line), self.rec, Some(field), self.spec, problem, act, detail);
        if act.changes_file() {
            self.changed = true;
        }
    }
}

/// Convert one field's text and store it. Empty text leaves the field unset (optional) or reports it (required).
fn put(rec: &mut Rec, cx: &mut Ctx, a: &AF, raw: &str) {
    let Some(idx) = rec.idx(a.stdf) else { return };
    let ty = rec.fields[idx].ty;
    let arr = rec.fields[idx].array.map(|(e, _)| e);
    let text = raw;
    if text.trim().is_empty() {
        match a.kind {
            All => rec.vals[idx] = Some(Val::U(255)),
            // An empty string is a valid STDF Cn value and a space is the spec's "unknown" for a C1 (STDF V4 p.11).
            Text if a.req => rec.vals[idx] = Some(Val::C(Vec::new())),
            Chr if a.req => rec.vals[idx] = Some(Val::C(vec![b' '])),
            IntList if a.req => {
                rec.vals[idx] = Some(Val::Arr(Vec::new()));
                if let Some((_, c)) = rec.fields[idx].array {
                    rec.set(c, Val::U(0));
                }
                cx.err(Severity::Warning, a.atdf, "required list is empty".into(), Action::Kept, Some("kept as an empty list".into()));
            }
            // An optional list left empty has no entries, and its count is 0: for an RDR, every bin was retested.
            IntList => {
                rec.vals[idx] = Some(Val::Arr(Vec::new()));
                if let Some((_, c)) = rec.fields[idx].array {
                    rec.set(c, Val::U(0));
                }
            }
            _ if a.req => cx.err(Severity::Error, a.atdf, "required field is empty".into(), Action::Placeholder, Some("the STDF placeholder for a missing required value is written".into())),
            _ => {}
        }
        return;
    }
    match a.kind {
        Int | All => {
            let t = text.trim();
            match t.parse::<i128>() {
                Ok(v) if width_ok(ty, v) => rec.vals[idx] = Some(num_val(ty, v)),
                Ok(v) => cx.err(Severity::Error, a.atdf, format!("{v} does not fit the STDF field {}", a.stdf), Action::Dropped, Some("treated as missing".into())),
                Err(_) => cx.err(Severity::Error, a.atdf, format!("{t:?} is not an integer"), Action::Dropped, Some("treated as missing".into())),
            }
            if t != text {
                cx.err(Severity::Warning, a.atdf, "stray spaces around a number".into(), Action::Corrected, None);
            }
        }
        Float => match text.trim().parse::<f64>() {
            Ok(v) if v.is_finite() => rec.vals[idx] = Some(Val::R(v)),
            _ => cx.err(Severity::Error, a.atdf, format!("{:?} is not a decimal or floating point number", text.trim()), Action::Dropped, Some("treated as missing".into())),
        },
        Time => match parse_time(text) {
            Some(t) => rec.vals[idx] = Some(Val::U(t as u64)),
            None => cx.err(Severity::Error, a.atdf, format!("{:?} is not hh:mm:ss DD-MMM-YYYY", text.trim()), Action::Dropped, Some("treated as missing (STDF time 0)".into())),
        },
        Text | Chr => {
            // Trailing spaces are deleted and long text is cut on conversion (ATDF p.1-5, p.1-8).
            let mut b: Vec<u8> = text.chars().map(|c| c as u32 as u8).collect();
            while b.last() == Some(&b' ') {
                b.pop();
            }
            let limit = if a.kind == Chr || ty == Ty::C1 { 1 } else if ty == Ty::Sn { 65535 } else { 255 };
            if b.len() > limit {
                cx.err(Severity::Warning, a.atdf, format!("{} characters; the STDF field holds {limit}", b.len()), Action::Truncated, None);
                b.truncate(limit);
            }
            if b.is_empty() {
                return;
            }
            rec.vals[idx] = Some(Val::C(b));
        }
        Hex => {
            let t = text.trim().trim_start_matches(['X', 'x']);
            if t.len() % 2 != 0 || !t.chars().all(|c| c.is_ascii_hexdigit()) {
                cx.err(Severity::Error, a.atdf, format!("{:?} is not hexadecimal bytes", text.trim()), Action::Dropped, Some("treated as missing".into()));
                return;
            }
            let bytes: Vec<u8> = (0..t.len() / 2).map(|i| u8::from_str_radix(&t[2 * i..2 * i + 2], 16).unwrap()).collect();
            rec.vals[idx] = Some(Val::B(bytes));
        }
        IntList => {
            let mut v = Vec::new();
            for part in text.split(',') {
                match part.trim().parse::<i128>() {
                    Ok(x) if arr.map(|e| width_ok(e, x)).unwrap_or(true) => v.push(num_val(arr.unwrap_or(Ty::U2), x)),
                    _ => cx.err(Severity::Error, a.atdf, format!("{:?} in the list is not a valid integer", part.trim()), Action::Dropped, Some("element dropped".into())),
                }
            }
            rec.vals[idx] = Some(Val::Arr(v));
            // The count field follows from the array.
            if let Some((_, c)) = rec.fields[idx].array {
                let n = if let Some(Val::Arr(a)) = &rec.vals[idx] { a.len() } else { 0 };
                rec.set(c, Val::U(n as u64));
            }
        }
    }
}

fn split_fields<'a>(rest: &'a str, sep: char) -> Vec<&'a str> {
    if rest.is_empty() {
        Vec::new()
    } else {
        rest.split(sep).collect()
    }
}

pub fn parse(data: &[u8], rep: &mut Report) -> Result<Parsed, String> {
    parse_with(data, true, rep)
}

/// The separator: the sixth character of the file (ATDF p.1-4, p.2-4).
fn separator(data: &[u8]) -> char {
    if data.starts_with(b"FAR:") {
        if let Some(&c) = data.get(5) {
            let c = c as char;
            if !c.is_ascii_alphanumeric() && c != ' ' && c != '\n' && c != '\r' {
                return c;
            }
        }
    }
    '|'
}

/// `fold` leaves stretches of clean, well-paired parts in the input instead of holding their records.
pub fn parse_with(data: &[u8], fold: bool, rep: &mut Report) -> Result<Parsed, String> {
    if data.is_empty() {
        return Err("the file is empty".into());
    }
    if data.iter().any(|&b| b >= 0x80) {
        rep.add(Severity::Warning, None, "-", None, "ATDF p.1-8", "the file has bytes above 127; ATDF is normally 7-bit ASCII", Action::Kept, None);
    }
    if data.contains(&b'\r') {
        rep.add(Severity::Info, None, "-", None, "ATDF p.1-4", "the file ends its lines with CR LF or CR; this is legal", Action::Normalised, Some("written with LF".into()));
    }
    let sep = separator(data);
    if sep != '|' {
        rep.add(Severity::Info, Some(1), "FAR", None, "ATDF p.1-4", format!("the file uses {sep:?} as field separator; this is legal"), Action::Normalised, Some("written with '|'".into()));
    }
    let mut scaled = true;
    let mut seen = 0u64;
    let (mut continued, mut first_continued) = (0u64, 0u64);
    let mut sink = crate::fold::Sink::new(fold, false, Some((sep, true)));
    for it in Logical::new(data, 0, 0) {
        seen += 1;
        if it.continued {
            continued += 1;
            if first_continued == 0 {
                first_continued = it.line;
            }
        }
        let Some(mut rec) = read_record(&it.text, it.line, sep, &mut scaled, rep) else { continue };
        // Check the record now, while it is held, so that a clean one can be left in the input.
        crate::record::complete(&mut rec, rep);
        crate::check::check_values(&mut rec, rep);
        rec.checked = true;
        sink.set_atdf(sep, scaled);
        sink.add(rec, it.start, it.end, true);
    }
    if seen == 0 {
        return Err("the file has no records".into());
    }
    if continued > 0 {
        rep.add(Severity::Info, Some(first_continued), "-", None, "ATDF p.1-5", format!("{continued} record(s) continue on the following line(s); this is legal"), Action::Normalised, Some("each is written on one line".into()));
    }
    Ok(Parsed { recs: sink.finish(), order: Order::Le })
}

/// The record at `index` (counting records, not lines) of an ATDF file.
pub fn record_at(data: &[u8], index: usize) -> Option<Rec> {
    let sep = separator(data);
    let mut scaled = true;
    let mut scratch = Report::new("", "");
    let mut n = 0usize;
    for it in Logical::new(data, 0, 0) {
        let Some(mut rec) = read_record(&it.text, it.line, sep, &mut scaled, &mut scratch) else { continue };
        if n == index {
            crate::record::complete(&mut rec, &mut scratch);
            return Some(rec);
        }
        n += 1;
    }
    None
}

/// Every record of an ATDF file, whether it read without a problem and the bytes it covers, in the order `record_at`
/// counts them. An error
/// means the file cannot be edited as it stands.
pub(crate) fn records(data: &[u8]) -> Result<Vec<(Rec, bool, std::ops::Range<usize>)>, String> {
    let sep = separator(data);
    if sep != '|' {
        return Err(format!("the file uses {sep:?} as field separator"));
    }
    let mut scaled = true;
    let mut out = Vec::new();
    for it in Logical::new(data, 0, 0) {
        let mut rep = Report::new("", "");
        let Some(mut rec) = read_record(&it.text, it.line, sep, &mut scaled, &mut rep) else { return Err(format!("line {} is not a record", it.line)) };
        crate::record::complete(&mut rec, &mut rep);
        out.push((rec, rep.issues.iter().all(|i| i.severity == Severity::Info), it.start..it.end));
    }
    Ok(out)
}

/// One record as a line of an ATDF file, with its line end.
pub(crate) fn line_of(rec: &Rec) -> Vec<u8> {
    let mut text = String::new();
    write_one(rec, &mut text, &mut Report::new("", ""));
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text.chars().map(|c| c as u32 as u8).collect()
}

/// Copy an ATDF file, applying the edits of `sess` record by record. Records without edits are copied as they are.
pub(crate) fn patch(data: &[u8], sess: &mut crate::edit::Session, out: &mut Vec<u8>) {
    use crate::edit::Step;
    let sep = separator(data);
    let mut scaled = true;
    let mut scratch = Report::new("", "");
    let mut index = 0usize;
    // The line the next record starts on in the new text.
    let mut line = 1u64;
    let newlines = |b: &[u8]| b.iter().filter(|&&c| c == b'\n').count() as u64;
    for it in Logical::new(data, 0, 0) {
        let Some(mut rec) = read_record(&it.text, it.line, sep, &mut scaled, &mut scratch) else { continue };
        let (step, _) = sess.step(index, || {
            crate::record::complete(&mut rec, &mut scratch);
            rec
        });
        let at = index;
        index += 1;
        if matches!(step, Step::Drop) {
            continue;
        }
        if out.last().map(|&c| c != b'\n' && c != b'\r').unwrap_or(false) {
            out.push(b'\n');
            line += 1;
        }
        sess.wrote(at, line);
        match step {
            Step::Copy => {
                let chunk = &data[it.start..it.end];
                out.extend_from_slice(chunk);
                line += newlines(chunk);
            }
            Step::Replace(rec) => {
                let mut bytes = line_of(&rec);
                // The record keeps the line end it had.
                if data[it.start..it.end].ends_with(b"\r\n") {
                    bytes.insert(bytes.len() - 1, b'\r');
                }
                out.extend_from_slice(&bytes);
                line += newlines(&bytes);
            }
            Step::Drop => {}
        }
    }
}

/// Give each note the line its record starts on in the edited file.
pub(crate) fn fill_lines(data: &[u8], notes: &mut [crate::edit::Note]) {
    let sep = separator(data);
    let mut scaled = true;
    let mut scratch = Report::new("", "");
    let mut n = 0usize;
    let mut lines: std::collections::HashMap<usize, u64> = std::collections::HashMap::new();
    for it in Logical::new(data, 0, 0) {
        if read_record(&it.text, it.line, sep, &mut scaled, &mut scratch).is_none() {
            continue;
        }
        lines.insert(n, it.line);
        n += 1;
    }
    for note in notes.iter_mut().filter(|n| n.action == crate::report::Action::Edited) {
        if let Some(l) = lines.get(&note.index) {
            note.at = Some(*l);
        }
    }
}

/// Read the records of a stretch kept in the input again.
pub fn for_each_in_run(data: &[u8], run: &RunInfo, mut f: impl FnMut(Rec)) {
    let (sep, mut scaled) = run.atdf.unwrap_or(('|', true));
    let mut scratch = Report::new("", "");
    let mut it = Logical::new(data, run.start, run.first_at.saturating_sub(1));
    while let Some(item) = it.next() {
        if item.start >= run.end {
            break;
        }
        if let Some(mut rec) = read_record(&item.text, item.line, sep, &mut scaled, &mut scratch) {
            crate::record::complete(&mut rec, &mut scratch);
            crate::check::check_values(&mut rec, &mut scratch);
            f(rec);
        }
    }
}

/// One logical record's text as a record, or `None` when it cannot be one.
fn read_record(l: &str, line: u64, sep: char, scaled: &mut bool, rep: &mut Report) -> Option<Rec> {
    let line = &line;
    let Some((name, rest)) = l.split_once(':') else {
        rep.add(Severity::Error, Some(*line), "-", None, "ATDF p.1-4", "line has no record header (NAME:)", Action::Dropped, None);
        return None;
    };
    let name = name.trim_end();
    let Some(def) = by_name(name).filter(|d| d.since == crate::layout::Since::V4 && d.fields.is_some()) else {
        rep.add(Severity::Error, Some(*line), name, None, "ATDF p.2-2", format!("{name} is not an ATDF record type"), Action::Dropped, None);
        return None;
    };
    let fields = split_fields(rest, sep);
    Some(read_fields(def, &fields, *line, scaled, rep))
}

/// The record of type `def` that the field texts give, with what is wrong with them in `rep`.
pub(crate) fn read_fields(def: &'static RecDef, fields: &[&str], line: u64, scaled: &mut bool, rep: &mut Report) -> Rec {
    let scaled_now = *scaled;
    let spec = spec_of(def.name);
    let mut rec = Rec::blank(def);
    rec.synthesised = false;
    rec.at = line;
    // Start from "nothing given": required fields are filled again by `complete` if left empty.
    for v in rec.vals.iter_mut() {
        *v = None;
    }
    let mut cx = Ctx { rep, line, rec: def.name, spec, changed: false };
    match def.name {
        "FAR" => {
            rec = far_in(fields, &mut cx, scaled);
            rec.at = line;
        }
        "PRR" => prr_in(&mut rec, fields, &mut cx),
        "TSR" => tsr_in(&mut rec, fields, &mut cx),
        "PTR" | "MPR" => ptr_mpr_in(&mut rec, fields, &mut cx, scaled_now),
        "FTR" => ftr_in(&mut rec, fields, &mut cx),
        "PLR" => plr_in(&mut rec, fields, &mut cx),
        "GDR" => gdr_in(&mut rec, fields, &mut cx),
        n => {
            let table = SIMPLE.iter().find(|s| s.0 == n).map(|s| s.2).unwrap_or(&[]);
            if fields.len() > table.len() {
                cx.err(Severity::Warning, "-", format!("{} fields; the spec defines {}", fields.len(), table.len()), Action::Dropped, Some("the extra fields were removed".into()));
            }
            for (i, a) in table.iter().enumerate() {
                put(&mut rec, &mut cx, a, fields.get(i).copied().unwrap_or(""));
            }
        }
    }
    rec.repaired = cx.changed;
    // An ATDF field left empty is an STDF field with the spec's missing encoding (ATDF p.1-6), not a defect.
    if let Some(last) = rec.vals.iter().rposition(|v| v.is_some()) {
        for i in 0..last {
            if rec.vals[i].is_none() && rec.fields[i].optional() && rec.fields[i].array.is_none() {
                rec.vals[i] = Some(crate::record::missing_val(&rec.fields[i]));
            }
        }
    }
    rec
}

fn far_in(f: &[&str], cx: &mut Ctx, scaled: &mut bool) -> Rec {
    let mut far = Rec::blank(by_name("FAR").unwrap());
    far.synthesised = false;
    far.set("CPU_TYPE", Val::U(2));
    far.set("STDF_VER", Val::U(4));
    let get = |i: usize| f.get(i).map(|s| s.trim()).unwrap_or("");
    if get(0) != "A" {
        cx.err(Severity::Error, "Data File Type", format!("{:?} is not A", get(0)), Action::Corrected, Some("A".into()));
    }
    if get(1) != "4" {
        cx.err(Severity::Warning, "STDF Version", format!("{:?} is not 4", get(1)), Action::Corrected, Some("4".into()));
    }
    if get(2) != "2" {
        cx.err(Severity::Info, "ATDF Version", format!("version {:?}; this tool reads ATDF version 2", get(2)), Action::Noted, None);
    }
    match get(3) {
        "" | "S" => *scaled = true,
        "U" => *scaled = false,
        o => cx.err(Severity::Warning, "Scaling Flag", format!("{o:?} is not S or U; scaled data assumed"), Action::Defaulted, Some("S".into())),
    }
    far
}

fn text_of(f: &[&str], i: usize) -> String {
    f.get(i).copied().unwrap_or("").to_string()
}

fn set_text(rec: &mut Rec, cx: &mut Ctx, field: &str, s: &str) {
    let mut b: Vec<u8> = s.chars().map(|c| c as u32 as u8).collect();
    while b.last() == Some(&b' ') {
        b.pop();
    }
    // Long text is cut on conversion (ATDF p.1-8), and the report says so, as `put` does.
    if b.len() > 255 {
        cx.err(Severity::Warning, field, format!("{} characters; the STDF field holds 255", b.len()), Action::Truncated, None);
        b.truncate(255);
    }
    if !b.is_empty() {
        rec.set(field, Val::C(b));
    }
}

fn put_one(rec: &mut Rec, cx: &mut Ctx, atdf: &'static str, stdf: &'static str, kind: K, req: bool, raw: &str) {
    put(rec, cx, &AF { atdf, stdf, kind, req }, raw);
}

fn prr_in(rec: &mut Rec, f: &[&str], cx: &mut Ctx) {
    let n = atdf_view::names("PRR");
    put_one(rec, cx, n[0], "HEAD_NUM", Int, true, &text_of(f, 0));
    put_one(rec, cx, n[1], "SITE_NUM", Int, true, &text_of(f, 1));
    set_text(rec, cx, "PART_ID", f.get(2).copied().unwrap_or(""));
    put_one(rec, cx, n[3], "NUM_TEST", Int, true, &text_of(f, 3));
    let mut flg: u8 = 0;
    match f.get(4).map(|s| s.trim()).unwrap_or("") {
        "P" => {}
        "F" => flg |= 0x08,
        "" => flg |= 0x10,
        o => {
            cx.err(Severity::Error, n[4], format!("{o:?} is not P or F"), Action::Defaulted, Some("no pass/fail indication (PART_FLG bit 4)".into()));
            flg |= 0x10;
        }
    }
    put_one(rec, cx, n[5], "HARD_BIN", Int, true, &text_of(f, 5));
    put_one(rec, cx, n[6], "SOFT_BIN", Int, false, &text_of(f, 6));
    put_one(rec, cx, n[7], "X_COORD", Int, false, &text_of(f, 7));
    put_one(rec, cx, n[8], "Y_COORD", Int, false, &text_of(f, 8));
    match f.get(9).map(|s| s.trim()).unwrap_or("") {
        "" => {}
        "I" => flg |= 0x01,
        "C" => flg |= 0x02,
        o => cx.err(Severity::Error, n[9], format!("{o:?} is not I or C"), Action::Dropped, None),
    }
    match f.get(10).map(|s| s.trim()).unwrap_or("") {
        "" => {}
        "Y" => flg |= 0x04,
        o => cx.err(Severity::Error, n[10], format!("{o:?} is not Y"), Action::Dropped, None),
    }
    rec.set("PART_FLG", Val::B(vec![flg]));
    put_one(rec, cx, n[11], "TEST_T", Int, false, &text_of(f, 11));
    set_text(rec, cx, "PART_TXT", f.get(12).copied().unwrap_or(""));
    put_one(rec, cx, n[13], "PART_FIX", Hex, false, &text_of(f, 13));
    if f.len() > 14 {
        cx.err(Severity::Warning, "-", format!("{} fields; the spec defines 14", f.len()), Action::Dropped, Some("the extra fields were removed".into()));
    }
}

fn tsr_in(rec: &mut Rec, f: &[&str], cx: &mut Ctx) {
    let n = atdf_view::names("TSR");
    put_one(rec, cx, n[0], "HEAD_NUM", All, false, &text_of(f, 0));
    put_one(rec, cx, n[1], "SITE_NUM", All, false, &text_of(f, 1));
    put_one(rec, cx, n[2], "TEST_NUM", Int, true, &text_of(f, 2));
    set_text(rec, cx, "TEST_NAM", f.get(3).copied().unwrap_or(""));
    put_one(rec, cx, n[4], "TEST_TYP", Chr, false, &text_of(f, 4));
    put_one(rec, cx, n[5], "EXEC_CNT", Int, false, &text_of(f, 5));
    put_one(rec, cx, n[6], "FAIL_CNT", Int, false, &text_of(f, 6));
    put_one(rec, cx, n[7], "ALRM_CNT", Int, false, &text_of(f, 7));
    set_text(rec, cx, "SEQ_NAME", f.get(8).copied().unwrap_or(""));
    set_text(rec, cx, "TEST_LBL", f.get(9).copied().unwrap_or(""));
    let mut opt: u8 = 0b1100_1000; // bits 3, 6, 7 are reserved and must be 1 (STDF V4 p.44)
    for (i, (atdf, stdf, bit)) in [(n[10], "TEST_TIM", 2u8), (n[11], "TEST_MIN", 0), (n[12], "TEST_MAX", 1), (n[13], "TST_SUMS", 4), (n[14], "TST_SQRS", 5)].into_iter().enumerate() {
        let t = text_of(f, 10 + i);
        if t.trim().is_empty() {
            opt |= 1 << bit;
        } else {
            put_one(rec, cx, atdf, stdf, Float, false, &t);
            if rec.get(stdf).is_none() {
                opt |= 1 << bit;
            }
        }
    }
    rec.set("OPT_FLAG", Val::B(vec![opt]));
    // Fields that are set to "missing" must still hold a value in front of the flag byte's followers.
    for (stdf, bit) in [("TEST_TIM", 2u8), ("TEST_MIN", 0), ("TEST_MAX", 1), ("TST_SUMS", 4), ("TST_SQRS", 5)] {
        if opt & (1 << bit) != 0 && rec.get(stdf).is_none() {
            rec.set(stdf, Val::R(0.0));
        }
    }
    if f.len() > 15 {
        cx.err(Severity::Warning, "-", format!("{} fields; the spec defines 15", f.len()), Action::Dropped, Some("the extra fields were removed".into()));
    }
}

/// PTR and MPR share their pass/fail, alarm and limit-compare fields.
fn flags_in(rec: &mut Rec, cx: &mut Ctx, pf: &str, alarm: &str, cmp: &str, allow_alt: bool) {
    let (mut tf, mut pm): (u8, u8) = (0, 0);
    match pf.trim() {
        "P" => {}
        "F" => tf |= 0x80,
        "A" if allow_alt => pm |= 0x20,
        "" => tf |= 0x40,
        o => {
            cx.err(Severity::Error, PASS_FAIL, format!("{o:?} is not A, F or P"), Action::Defaulted, Some("no pass/fail indication (TEST_FLG bit 6)".into()));
            tf |= 0x40;
        }
    }
    for c in alarm.trim().chars() {
        match c {
            'A' => tf |= 0x01,
            'U' => tf |= 0x04,
            'T' => tf |= 0x08,
            'N' => tf |= 0x10,
            'X' => tf |= 0x20,
            'S' => pm |= 0x01,
            'D' => pm |= 0x02,
            'O' => pm |= 0x04,
            'H' => pm |= 0x08,
            'L' => pm |= 0x10,
            o => cx.err(Severity::Error, ALARMS, format!("{o:?} is not an alarm flag"), Action::Dropped, None),
        }
    }
    for c in cmp.trim().chars() {
        match c {
            'L' => pm |= 0x40,
            'H' => pm |= 0x80,
            o => cx.err(Severity::Error, COMPARE, format!("{o:?} is not L or H"), Action::Dropped, None),
        }
    }
    rec.set("TEST_FLG", Val::B(vec![tf]));
    if rec.idx("PARM_FLG").is_some() {
        rec.set("PARM_FLG", Val::B(vec![pm]));
    }
}

/// A units prefix and its STDF scaling code (ATDF p.3-4).
fn unit_prefix(units: &str) -> Option<(char, i8)> {
    let c = units.chars().next()?;
    let code = match c {
        'f' => 15,
        'p' => 12,
        'n' => 9,
        'u' => 6,
        'm' => 3,
        '%' => 2,
        'K' => -3,
        'M' => -6,
        'G' => -9,
        'T' => -12,
        _ => return None,
    };
    if units.len() > 1 {
        Some((c, code))
    } else {
        None
    }
}

/// The entries of a comma-separated ATDF list, read with `parse`. An entry that cannot be read is reported once for the
/// field and written as `placeholder`, so that the entries after it keep their positions.
fn list_in<T: Clone>(cx: &mut Ctx, field: &str, text: &str, placeholder: T, shown: &str, parse: impl Fn(&str) -> Option<T>) -> Vec<T> {
    if text.trim().is_empty() {
        return Vec::new();
    }
    let mut bad = Vec::new();
    let out = text
        .split(',')
        .enumerate()
        .map(|(i, e)| {
            parse(e.trim()).unwrap_or_else(|| {
                bad.push(format!("{:?} (entry {})", e.trim(), i + 1));
                placeholder.clone()
            })
        })
        .collect();
    if !bad.is_empty() {
        cx.err(Severity::Error, field, format!("{} cannot be read", bad.join(", ")), Action::Placeholder, Some(format!("written as {shown}, so that the entries after it keep their places")));
    }
    out
}

/// State lists: each character of each entry is one hexadecimal state.
fn states_in(cx: &mut Ctx, field: &str, text: &str) -> Vec<u64> {
    let mut bad = Vec::new();
    let mut out = Vec::new();
    for c in text.split(',').flat_map(|x| x.trim().chars().collect::<Vec<_>>()) {
        out.push(c.to_digit(16).map(|d| d as u64).unwrap_or_else(|| {
            bad.push(format!("{c:?} (state {})", out.len() + 1));
            0
        }));
    }
    if !bad.is_empty() {
        cx.err(Severity::Error, field, format!("{} is not a hexadecimal state", bad.join(", ")), Action::Placeholder, Some("written as 0, so that the states after it keep their places".into()));
    }
    out
}

fn ptr_mpr_in(rec: &mut Rec, f: &[&str], cx: &mut Ctx, scaled: bool) {
    let is_ptr = rec.is("PTR");
    let n = atdf_view::names(if is_ptr { "PTR" } else { "MPR" });
    // ATDF positions.
    let (n_head, n_site) = (1, 2);
    put_one(rec, cx, n[0], "TEST_NUM", Int, true, &text_of(f, 0));
    put_one(rec, cx, n[n_head], "HEAD_NUM", Int, true, &text_of(f, n_head));
    put_one(rec, cx, n[n_site], "SITE_NUM", Int, true, &text_of(f, n_site));
    // PTR: result(3) pf(4) alarm(5) text(6) alarmid(7) cmp(8) units(9) lo(10) hi(11) rfmt(12) lfmt(13) hfmt(14) lospec(15) hispec(16) rscal(17) lscal(18) hscal(19)
    // MPR: states(3) results(4) pf(5) alarm(6) text(7) alarmid(8) cmp(9) units(10) lo(11) hi(12) start(13) incr(14) uin(15) indx(16) rfmt(17) lfmt(18) hfmt(19) lospec(20) hispec(21) rscal(22) lscal(23) hscal(24)
    let o = if is_ptr { 0 } else { 1 };
    let g = |i: usize| text_of(f, i);
    let result_missing;
    if is_ptr {
        put_one(rec, cx, n[3], "RESULT", Float, false, &g(3));
        result_missing = rec.get("RESULT").is_none();
    } else {
        result_missing = false;
        let st = states_in(cx, n[3], &g(3));
        let rs: Vec<f64> = list_in(cx, n[4], &g(4), f64::NAN, "NaN", |e| e.parse::<f64>().ok());
        let idx: Vec<u64> = list_in(cx, n[16], &g(16), 0, "0", |e| e.parse::<u64>().ok().filter(|n| *n <= 65535));
        let icnt = idx.len().max(st.len());
        // A list that is given but shorter than the other is filled up. An index list left out entirely is written as zeros.
        if !idx.is_empty() && !st.is_empty() && idx.len() != st.len() {
            let short = if idx.len() < st.len() { n[16] } else { n[3] };
            cx.err(Severity::Error, short, format!("{} state(s) but {} index(es)", st.len(), idx.len()), Action::Placeholder, Some(format!("{short} filled up to {icnt} with 0")));
        }
        rec.set("RTN_ICNT", Val::U(icnt as u64));
        rec.set("RSLT_CNT", Val::U(rs.len() as u64));
        let mut st = st;
        st.resize(icnt, 0);
        rec.set("RTN_STAT", Val::Arr(st.into_iter().map(Val::U).collect()));
        rec.set("RTN_RSLT", Val::Arr(rs.into_iter().map(Val::R).collect()));
        let mut idx = idx;
        idx.resize(icnt, 0);
        rec.set("RTN_INDX", Val::Arr(idx.into_iter().map(Val::U).collect()));
    }
    flags_in(rec, cx, &g(3 + o + 1), &g(3 + o + 2), &g(3 + o + 5), is_ptr || true);
    set_text(rec, cx, "TEST_TXT", &g(3 + o + 3));
    set_text(rec, cx, "ALARM_ID", &g(3 + o + 4));
    let mut units = g(3 + o + 6);
    let prefix = if scaled { None } else { unit_prefix(units.trim()) };
    if let Some((c, _)) = prefix {
        units = units.trim()[c.len_utf8()..].to_string();
    }
    set_text(rec, cx, "UNITS", &units);
    let (lo_i, hi_i) = (3 + o + 7, 3 + o + 8);
    let (lo_spec_i, hi_spec_i) = if is_ptr { (15, 16) } else { (20, 21) };
    let (rs_i, ls_i, hs_i) = if is_ptr { (17, 18, 19) } else { (22, 23, 24) };
    put_one(rec, cx, n[lo_i], "LO_LIMIT", Float, false, &g(lo_i));
    put_one(rec, cx, n[hi_i], "HI_LIMIT", Float, false, &g(hi_i));
    if !is_ptr {
        put_one(rec, cx, n[13], "START_IN", Float, false, &g(13));
        put_one(rec, cx, n[14], "INCR_IN", Float, false, &g(14));
        set_text(rec, cx, "UNITS_IN", &g(15));
    }
    set_text(rec, cx, "C_RESFMT", &g(if is_ptr { 12 } else { 17 }));
    set_text(rec, cx, "C_LLMFMT", &g(if is_ptr { 13 } else { 18 }));
    set_text(rec, cx, "C_HLMFMT", &g(if is_ptr { 14 } else { 19 }));
    put_one(rec, cx, n[lo_spec_i], "LO_SPEC", Float, false, &g(lo_spec_i));
    put_one(rec, cx, n[hi_spec_i], "HI_SPEC", Float, false, &g(hi_spec_i));
    put_one(rec, cx, n[rs_i], "RES_SCAL", Int, false, &g(rs_i));
    put_one(rec, cx, n[ls_i], "LLM_SCAL", Int, false, &g(ls_i));
    put_one(rec, cx, n[hs_i], "HLM_SCAL", Int, false, &g(hs_i));
    // Unscaled data: the prefix is removed, values are brought to whole units and the scale fields are generated (ATDF p.2-36).
    if let Some((_, code)) = prefix {
        let factor = 10f64.powi(-(code as i32));
        let names: &[&str] = if is_ptr { &["RESULT", "LO_LIMIT", "HI_LIMIT", "LO_SPEC", "HI_SPEC"] } else { &["LO_LIMIT", "HI_LIMIT", "LO_SPEC", "HI_SPEC"] };
        for n in names {
            if let Some(Val::R(x)) = rec.get(n).cloned() {
                rec.set(n, Val::R(x * factor));
            }
        }
        if !is_ptr {
            if let Some(Val::Arr(a)) = rec.get("RTN_RSLT").cloned() {
                rec.set("RTN_RSLT", Val::Arr(a.into_iter().map(|v| if let Val::R(x) = v { Val::R(x * factor) } else { v }).collect()));
            }
        }
        for n in ["RES_SCAL", "LLM_SCAL", "HLM_SCAL"] {
            rec.set(n, Val::I(code as i64));
        }
        cx.err(Severity::Info, n[3 + o + 6], format!("unscaled data with units prefix {:?}", prefix.unwrap().0), Action::Corrected, Some(format!("scaled to whole units, scale code {code}")));
    }
    // Optional Data flag (STDF V4 p.48, p.54): which values are absent.
    let mut opt: u8 = if is_ptr { 0x02 } else { 0x00 };
    let absent = |rec: &Rec, n: &str| rec.get(n).is_none();
    if absent(rec, "RES_SCAL") {
        opt |= 0x01;
    }
    if !is_ptr && absent(rec, "START_IN") {
        opt |= 0x02;
    }
    if absent(rec, "LO_SPEC") {
        opt |= 0x04;
    }
    if absent(rec, "HI_SPEC") {
        opt |= 0x08;
    }
    if absent(rec, "LO_LIMIT") {
        opt |= 0x10;
    }
    if absent(rec, "HI_LIMIT") {
        opt |= 0x20;
    }
    rec.set("OPT_FLAG", Val::B(vec![opt]));
    if is_ptr && result_missing {
        if let Some(Val::B(b)) = rec.get("TEST_FLG").cloned() {
            rec.set("TEST_FLG", Val::B(vec![b[0] | 0x02]));
        }
    }
    let _ = (ls_i, hs_i);
}

fn ftr_in(rec: &mut Rec, f: &[&str], cx: &mut Ctx) {
    let n = atdf_view::names("FTR");
    let g = |i: usize| text_of(f, i);
    put_one(rec, cx, n[0], "TEST_NUM", Int, true, &g(0));
    put_one(rec, cx, n[1], "HEAD_NUM", Int, true, &g(1));
    put_one(rec, cx, n[2], "SITE_NUM", Int, true, &g(2));
    let mut tf: u8 = 0;
    match g(3).trim() {
        "P" => {}
        "F" => tf |= 0x80,
        "" => tf |= 0x40,
        o => {
            cx.err(Severity::Error, n[3], format!("{o:?} is not F or P"), Action::Defaulted, Some("no pass/fail indication (TEST_FLG bit 6)".into()));
            tf |= 0x40;
        }
    }
    for c in g(4).trim().chars() {
        match c {
            'A' => tf |= 0x01,
            'U' => tf |= 0x04,
            'T' => tf |= 0x08,
            'N' => tf |= 0x10,
            'X' => tf |= 0x20,
            o => cx.err(Severity::Error, n[4], format!("{o:?} is not an alarm flag"), Action::Dropped, None),
        }
    }
    rec.set("TEST_FLG", Val::B(vec![tf]));
    set_text(rec, cx, "VECT_NAM", &g(5));
    set_text(rec, cx, "TIME_SET", &g(6));
    let mut opt: u8 = 0b1100_0000;
    for (i, (atdf, stdf, kind, bit)) in
        [(n[7], "CYCL_CNT", Int, 0u8), (n[8], "REL_VADR", Int, 1), (n[9], "REPT_CNT", Int, 2), (n[10], "NUM_FAIL", Int, 3), (n[11], "XFAIL_AD", Int, 4), (n[12], "YFAIL_AD", Int, 4), (n[13], "VECT_OFF", Int, 5)]
            .into_iter()
            .enumerate()
    {
        let mut t = g(7 + i);
        if stdf == "REL_VADR" && !t.trim().is_empty() {
            // Relative vector address is hexadecimal (ATDF p.2-42).
            match u64::from_str_radix(t.trim().trim_start_matches(['X', 'x']), 16) {
                Ok(v) => t = v.to_string(),
                Err(_) => {
                    cx.err(Severity::Error, atdf, format!("{:?} is not hexadecimal", t.trim()), Action::Dropped, Some("treated as missing".into()));
                    t.clear();
                }
            }
        }
        put_one(rec, cx, atdf, stdf, kind, false, &t);
        if rec.get(stdf).is_none() {
            opt |= 1 << bit;
        }
    }
    for (stdf, _) in [("CYCL_CNT", 0), ("REL_VADR", 1), ("REPT_CNT", 2), ("NUM_FAIL", 3), ("XFAIL_AD", 4), ("YFAIL_AD", 4), ("VECT_OFF", 5)] {
        if rec.get(stdf).is_none() {
            let z = rec.fields[rec.idx(stdf).unwrap()].ty;
            rec.set(stdf, num_val(z, 0));
        }
    }
    rec.set("OPT_FLAG", Val::B(vec![opt]));
    // Index/state arrays (ATDF p.2-43 to 2-45).
    let index = |e: &str| e.parse::<u64>().ok().filter(|n| *n <= 65535);
    let ri = list_in(cx, n[14], &g(14), 0, "0", index);
    let rs = states_in(cx, n[15], &g(15));
    let pi = list_in(cx, n[16], &g(16), 0, "0", index);
    let ps = states_in(cx, n[17], &g(17));
    if ri.len() != rs.len() {
        cx.err(Severity::Error, n[15], format!("{} index(es) but {} state(s)", ri.len(), rs.len()), Action::Corrected, Some(format!("both cut to {}", ri.len().min(rs.len()))));
    }
    if pi.len() != ps.len() {
        cx.err(Severity::Error, n[17], format!("{} index(es) but {} state(s)", pi.len(), ps.len()), Action::Corrected, Some(format!("both cut to {}", pi.len().min(ps.len()))));
    }
    let (rn, pn) = (ri.len().min(rs.len()), pi.len().min(ps.len()));
    rec.set("RTN_ICNT", Val::U(rn as u64));
    rec.set("PGM_ICNT", Val::U(pn as u64));
    rec.set("RTN_INDX", Val::Arr(ri[..rn].iter().map(|v| Val::U(*v)).collect()));
    rec.set("RTN_STAT", Val::Arr(rs[..rn].iter().map(|v| Val::U(*v)).collect()));
    rec.set("PGM_INDX", Val::Arr(pi[..pn].iter().map(|v| Val::U(*v)).collect()));
    rec.set("PGM_STAT", Val::Arr(ps[..pn].iter().map(|v| Val::U(*v)).collect()));
    let fail = list_in(cx, n[18], &g(18), None, "nothing", |e| e.parse::<u64>().ok().filter(|n| *n <= 65535).map(Some));
    rec.set("FAIL_PIN", bits_of(&fail.into_iter().flatten().collect::<Vec<_>>()));
    set_text(rec, cx, "OP_CODE", &g(19));
    set_text(rec, cx, "TEST_TXT", &g(20));
    set_text(rec, cx, "ALARM_ID", &g(21));
    set_text(rec, cx, "PROG_TXT", &g(22));
    set_text(rec, cx, "RSLT_TXT", &g(23));
    put_one(rec, cx, n[24], "PATG_NUM", Int, false, &g(24));
    let spin = list_in(cx, n[25], &g(25), None, "nothing", |e| e.parse::<u64>().ok().filter(|n| *n <= 65535).map(Some));
    rec.set("SPIN_MAP", bits_of(&spin.into_iter().flatten().collect::<Vec<_>>()));
}

/// A list of PMR indexes as the STDF bit field: bit n set for index n (STDF V4 p.58-59).
fn bits_of(idx: &[u64]) -> Val {
    let max = idx.iter().copied().max();
    match max {
        None => Val::D(0, Vec::new()),
        Some(m) => {
            let bits = m as usize + 1;
            let mut b = vec![0u8; bits.div_ceil(8)];
            for &i in idx {
                b[(i / 8) as usize] |= 1 << (i % 8);
            }
            Val::D(bits as u32, b)
        }
    }
}

fn indexes_of(v: Option<&Val>) -> Vec<u64> {
    let mut out = Vec::new();
    if let Some(Val::D(bits, b)) = v {
        for i in 0..*bits as usize {
            if b.get(i / 8).map(|x| x >> (i % 8) & 1 == 1).unwrap_or(false) {
                out.push(i as u64);
            }
        }
    }
    out
}

fn plr_in(rec: &mut Rec, f: &[&str], cx: &mut Ctx) {
    let names = atdf_view::names("PLR");
    let g = |i: usize| text_of(f, i);
    let idx: Vec<u64> = list_in(cx, names[0], &g(0), 0, "0", |e| e.parse::<u64>().ok().filter(|n| *n <= 65535));
    let n = idx.len();
    if n == 0 {
        cx.err(Severity::Error, names[0], "required field is empty".into(), Action::Placeholder, None);
    }
    rec.set("GRP_CNT", Val::U(n as u64));
    rec.set("GRP_INDX", Val::Arr(idx.into_iter().map(Val::U).collect()));
    // A list given with another length than the index list is cut or filled up with 0 (no mode, the default radix).
    let fit = |cx: &mut Ctx, field: &str, mut v: Vec<u64>| {
        if !v.is_empty() && v.len() != n {
            cx.err(Severity::Error, field, format!("{} entries for {n} index(es)", v.len()), Action::Corrected, Some(format!("{} to {n}", if v.len() > n { "cut" } else { "filled up with 0" })));
        }
        v.resize(n, 0);
        Val::Arr(v.into_iter().map(Val::U).collect())
    };
    let modes: Vec<u64> = list_in(cx, names[1], &g(1), 0, "0", |e| u64::from_str_radix(e, 16).ok().filter(|m| *m <= 65535));
    let radix: Vec<u64> = list_in(cx, names[2], &g(2), 0, "0 (the default radix)", |e| match e {
        "B" => Some(2),
        "O" => Some(8),
        "D" => Some(10),
        "H" => Some(16),
        "S" => Some(20),
        _ => None,
    });
    let modes = fit(cx, names[1], modes);
    let radix = fit(cx, names[2], radix);
    rec.set("GRP_MODE", modes);
    rec.set("GRP_RADX", radix);
    // State lists: one per index, separated by '/'; entries by ','; one or two characters each.
    for (pos, (chal, char_)) in [(3usize, ("PGM_CHAL", "PGM_CHAR")), (4, ("RTN_CHAL", "RTN_CHAR"))] {
        let lists: Vec<String> = g(pos).split('/').map(|s| s.to_string()).collect();
        let (mut left, mut right) = (Vec::new(), Vec::new());
        for i in 0..n {
            let l = lists.get(i).map(|s| s.as_str()).unwrap_or("");
            let (mut a, mut b) = (Vec::new(), Vec::new());
            for e in l.split(',').filter(|e| !e.is_empty()) {
                let c: Vec<char> = e.chars().collect();
                if c.len() == 1 {
                    b.push(c[0] as u32 as u8);
                    a.push(b' ');
                } else {
                    a.push(c[0] as u32 as u8);
                    b.push(c[1] as u32 as u8);
                }
            }
            if a.iter().all(|x| *x == b' ') {
                a.clear();
            }
            left.push(Val::C(a));
            right.push(Val::C(b));
        }
        rec.set(chal, Val::Arr(left));
        rec.set(char_, Val::Arr(right));
    }
}

fn gdr_in(rec: &mut Rec, f: &[&str], cx: &mut Ctx) {
    let mut raw: Vec<u8> = Vec::new();
    let mut count = 0u64;
    for (i, fld) in f.iter().enumerate() {
        let mut it = fld.chars();
        let Some(c) = it.next() else {
            cx.err(Severity::Error, "Generic Data", format!("field {} is empty", i + 1), Action::Dropped, None);
            continue;
        };
        let rest: String = it.collect();
        let t = rest.trim();
        let push_int = |raw: &mut Vec<u8>, code: u8, n: usize, v: i128, signed: bool| -> bool {
            let ok = if signed { v >= -(1i128 << (8 * n - 1)) && v < (1i128 << (8 * n - 1)) } else { v >= 0 && v < (1i128 << (8 * n)) };
            if !ok {
                return false;
            }
            raw.push(code);
            raw.extend((0..n).map(|k| (v >> (8 * k)) as u8));
            true
        };
        let ok = match c {
            'U' => t.parse::<i128>().map(|v| push_int(&mut raw, 1, 1, v, false)).unwrap_or(false),
            'M' => t.parse::<i128>().map(|v| push_int(&mut raw, 2, 2, v, false)).unwrap_or(false),
            'B' => t.parse::<i128>().map(|v| push_int(&mut raw, 3, 4, v, false)).unwrap_or(false),
            'I' => t.parse::<i128>().map(|v| push_int(&mut raw, 4, 1, v, true)).unwrap_or(false),
            'S' => t.parse::<i128>().map(|v| push_int(&mut raw, 5, 2, v, true)).unwrap_or(false),
            'L' => t.parse::<i128>().map(|v| push_int(&mut raw, 6, 4, v, true)).unwrap_or(false),
            'F' => t.parse::<f32>().map(|v| { raw.push(7); raw.extend(v.to_bits().to_le_bytes()); }).is_ok(),
            'D' => t.parse::<f64>().map(|v| { raw.push(8); raw.extend(v.to_bits().to_le_bytes()); }).is_ok(),
            'T' => {
                let b: Vec<u8> = rest.chars().map(|ch| ch as u32 as u8).take(255).collect();
                raw.push(10);
                raw.push(b.len() as u8);
                raw.extend(b);
                true
            }
            'X' | 'Y' => {
                let h = t.trim_start_matches(['X', 'x']);
                if h.len() % 2 == 0 && h.chars().all(|c| c.is_ascii_hexdigit()) && h.len() / 2 <= 255 {
                    let bytes: Vec<u8> = (0..h.len() / 2).map(|k| u8::from_str_radix(&h[2 * k..2 * k + 2], 16).unwrap()).collect();
                    if c == 'X' {
                        raw.push(11);
                        raw.push(bytes.len() as u8);
                    } else {
                        raw.push(12);
                        raw.extend(((bytes.len() * 8) as u16).to_le_bytes());
                    }
                    raw.extend(bytes);
                    true
                } else {
                    false
                }
            }
            'N' => t.parse::<u8>().ok().filter(|v| *v < 16).map(|v| { raw.push(13); raw.push(v); }).is_some(),
            _ => false,
        };
        if ok {
            count += 1;
        } else {
            cx.err(Severity::Error, "Generic Data", format!("field {} ({:?}) is not a valid typed value", i + 1, fld), Action::Dropped, None);
        }
    }
    rec.set("FLD_CNT", Val::U(count));
    rec.set("GEN_DATA", Val::Raw(raw));
}

// ---- writing -----------------------------------------------------------------------------------------------------------

fn is_missing(rec: &Rec, stdf: &str, v: &Val) -> bool {
    let Some(i) = rec.idx(stdf) else { return true };
    let f = &rec.fields[i];
    if f.optional() && f.array.is_none() && *v == crate::record::missing_val(f) {
        return true;
    }
    matches!(v, Val::C(b) if b.is_empty()) || matches!(v, Val::B(b) if b.is_empty()) || matches!(v, Val::D(0, _))
}

fn text_out(v: &Val) -> String {
    match v {
        Val::C(b) => crate::record::latin1(b),
        _ => String::new(),
    }
}

fn field_out(rec: &Rec, a: &AF) -> String {
    let Some(v) = rec.get(a.stdf) else { return String::new() };
    if a.kind == All {
        return if v.as_u() == Some(255) { String::new() } else { v.as_u().map(|x| x.to_string()).unwrap_or_default() };
    }
    if is_missing(rec, a.stdf, v) && !(a.kind == Time && a.req) {
        return String::new();
    }
    match (a.kind, v) {
        (Int | All, Val::U(x)) => x.to_string(),
        (Int | All, Val::I(x)) => x.to_string(),
        (Float, Val::R(x)) => fmt_real(*x),
        (Time, Val::U(t)) => format_time(*t as u32),
        (Text | Chr, Val::C(_)) => text_out(v),
        (Hex, Val::B(b)) => b.iter().map(|x| format!("{x:02X}")).collect(),
        (IntList, Val::Arr(a)) => a.iter().filter_map(|e| e.as_i().map(|x| x.to_string())).collect::<Vec<_>>().join(","),
        _ => String::new(),
    }
}

/// A real number as the shortest text that reads back as the same f32 value.
fn fmt_real(x: f64) -> String {
    let f = x as f32;
    if x == f as f64 || x.abs() < f32::MAX as f64 {
        format!("{f}")
    } else {
        format!("{x}")
    }
}

fn trim_tail(mut f: Vec<String>) -> Vec<String> {
    while f.last().map(|s| s.is_empty()).unwrap_or(false) {
        f.pop();
    }
    f
}

fn flag_letters(tf: u8, pm: u8, ftr: bool) -> (String, String, String, String) {
    let pf = if tf & 0x40 != 0 { "" } else if tf & 0x80 != 0 { "F" } else if pm & 0x20 != 0 && !ftr { "A" } else { "P" };
    let mut alarm = String::new();
    for (bit, c) in [(0x01u8, 'A'), (0x04, 'U'), (0x08, 'T'), (0x10, 'N'), (0x20, 'X')] {
        if tf & bit != 0 {
            alarm.push(c);
        }
    }
    if !ftr {
        for (bit, c) in [(0x01u8, 'S'), (0x02, 'D'), (0x04, 'O'), (0x08, 'H'), (0x10, 'L')] {
            if pm & bit != 0 {
                alarm.push(c);
            }
        }
    }
    let mut cmp = String::new();
    if pm & 0x40 != 0 {
        cmp.push('L');
    }
    if pm & 0x80 != 0 {
        cmp.push('H');
    }
    (pf.to_string(), alarm, cmp, String::new())
}

pub(crate) fn rec_to_fields(rec: &Rec) -> Vec<String> {
    let name = rec.def.map(|d| d.name).unwrap_or("");
    let u = |n: &str| rec.u(n).unwrap_or(0);
    let opt = |n: &str| rec.get(n).and_then(|v| v.as_u()).unwrap_or(0xFF);
    let txt = |n: &str| rec.get(n).map(text_out).unwrap_or_default();
    let real = |n: &str, bit_field: &str, bit: u8, mask: u64| -> String {
        if opt(bit_field) & (1 << bit) as u64 & mask != 0 {
            return String::new();
        }
        match rec.get(n) {
            Some(Val::R(x)) => fmt_real(*x),
            _ => String::new(),
        }
    };
    let miss_i = |n: &str, m: i64| -> String { match rec.i(n) { Some(x) if x != m => x.to_string(), _ => String::new() } };
    match name {
        "FAR" => vec!["A".into(), "4".into(), "2".into(), "S".into()],
        "PRR" => {
            let flg = u("PART_FLG");
            let pf = if flg & 0x10 != 0 { "" } else if flg & 0x08 != 0 { "F" } else { "P" };
            let retest = if flg & 1 != 0 { "I" } else if flg & 2 != 0 { "C" } else { "" };
            trim_tail(vec![
                u("HEAD_NUM").to_string(),
                u("SITE_NUM").to_string(),
                txt("PART_ID"),
                u("NUM_TEST").to_string(),
                pf.into(),
                u("HARD_BIN").to_string(),
                match rec.u("SOFT_BIN") { Some(65535) | None => String::new(), Some(x) => x.to_string() },
                miss_i("X_COORD", -32768),
                miss_i("Y_COORD", -32768),
                retest.into(),
                if flg & 4 != 0 { "Y".into() } else { String::new() },
                match rec.u("TEST_T") { Some(0) | None => String::new(), Some(x) => x.to_string() },
                txt("PART_TXT"),
                match rec.get("PART_FIX") { Some(Val::B(b)) => b.iter().map(|x| format!("{x:02X}")).collect(), _ => String::new() },
            ])
        }
        "TSR" => {
            let o = opt("OPT_FLAG");
            let cnt = |n: &str| match rec.u(n) { Some(0xFFFF_FFFF) | None => String::new(), Some(x) => x.to_string() };
            let hs = |n: &str| match rec.u(n) { Some(255) | None => String::new(), Some(x) => x.to_string() };
            trim_tail(vec![
                hs("HEAD_NUM"),
                hs("SITE_NUM"),
                u("TEST_NUM").to_string(),
                txt("TEST_NAM"),
                txt("TEST_TYP").trim().to_string(),
                cnt("EXEC_CNT"),
                cnt("FAIL_CNT"),
                cnt("ALRM_CNT"),
                txt("SEQ_NAME"),
                txt("TEST_LBL"),
                real("TEST_TIM", "OPT_FLAG", 2, 255),
                real("TEST_MIN", "OPT_FLAG", 0, 255),
                real("TEST_MAX", "OPT_FLAG", 1, 255),
                real("TST_SUMS", "OPT_FLAG", 4, 255),
                real("TST_SQRS", "OPT_FLAG", 5, 255),
            ])
            .into_iter()
            .map(|s| if o == 0 { s } else { s })
            .collect()
        }
        "PTR" | "MPR" => {
            let is_ptr = name == "PTR";
            let tf = u("TEST_FLG") as u8;
            let pm = u("PARM_FLG") as u8;
            let (pf, alarm, cmp, _) = flag_letters(tf, pm, false);
            let o = opt("OPT_FLAG");
            let res = if is_ptr && tf & 0x02 == 0 { real("RESULT", "TEST_FLG", 9, 0).to_string() } else { String::new() };
            let lim = |n: &str, bit: u8| -> String {
                if o & (1 << bit) != 0 || o & (1 << (bit + 2).min(7)) != 0 && (bit == 4 || bit == 5) && false {
                    String::new()
                } else {
                    real(n, "OPT_FLAG", 9, 0)
                }
            };
            // A scale of 0 is the default, so it is left out; it reads back as the same value.
            let scal = |n: &str, bit: u8| -> String { if o & (1 << bit) != 0 { String::new() } else { match rec.i(n) { Some(0) | None => String::new(), Some(x) => x.to_string() } } };
            let lo_none = o & 0x50 != 0;
            let hi_none = o & 0xA0 != 0;
            let (lo, hi) = (if lo_none { String::new() } else { lim("LO_LIMIT", 4) }, if hi_none { String::new() } else { lim("HI_LIMIT", 5) });
            let lospec = if o & 0x04 != 0 { String::new() } else { real("LO_SPEC", "OPT_FLAG", 9, 0) };
            let hispec = if o & 0x08 != 0 { String::new() } else { real("HI_SPEC", "OPT_FLAG", 9, 0) };
            let (rs, ls, hs) = (scal("RES_SCAL", 0), if lo_none { String::new() } else { scal("LLM_SCAL", 9) }, if hi_none { String::new() } else { scal("HLM_SCAL", 9) });
            if is_ptr {
                trim_tail(vec![
                    u("TEST_NUM").to_string(),
                    u("HEAD_NUM").to_string(),
                    u("SITE_NUM").to_string(),
                    res,
                    pf,
                    alarm,
                    txt("TEST_TXT"),
                    txt("ALARM_ID"),
                    cmp,
                    txt("UNITS"),
                    lo,
                    hi,
                    txt("C_RESFMT"),
                    txt("C_LLMFMT"),
                    txt("C_HLMFMT"),
                    lospec,
                    hispec,
                    rs,
                    ls,
                    hs,
                ])
            } else {
                let states = match rec.get("RTN_STAT") { Some(Val::Arr(a)) => a.iter().filter_map(|x| x.as_u()).map(|d| format!("{d:X}")).collect::<Vec<_>>().join(","), _ => String::new() };
                let results = match rec.get("RTN_RSLT") { Some(Val::Arr(a)) => a.iter().filter_map(|x| if let Val::R(r) = x { Some(fmt_real(*r)) } else { None }).collect::<Vec<_>>().join(","), _ => String::new() };
                let indx = match rec.get("RTN_INDX") { Some(Val::Arr(a)) => a.iter().filter_map(|x| x.as_u()).map(|d| d.to_string()).collect::<Vec<_>>().join(","), _ => String::new() };
                let (start, incr) = if o & 0x02 != 0 { (String::new(), String::new()) } else { (real("START_IN", "OPT_FLAG", 9, 0), real("INCR_IN", "OPT_FLAG", 9, 0)) };
                trim_tail(vec![
                    u("TEST_NUM").to_string(),
                    u("HEAD_NUM").to_string(),
                    u("SITE_NUM").to_string(),
                    states,
                    results,
                    pf,
                    alarm,
                    txt("TEST_TXT"),
                    txt("ALARM_ID"),
                    cmp,
                    txt("UNITS"),
                    lo,
                    hi,
                    start,
                    incr,
                    txt("UNITS_IN"),
                    indx,
                    txt("C_RESFMT"),
                    txt("C_LLMFMT"),
                    txt("C_HLMFMT"),
                    lospec,
                    hispec,
                    rs,
                    ls,
                    hs,
                ])
            }
        }
        "FTR" => {
            let tf = u("TEST_FLG") as u8;
            let (pf, alarm, _, _) = flag_letters(tf, 0, true);
            let o = opt("OPT_FLAG");
            let ov = |n: &str, bit: u8, hex: bool| -> String {
                if o & (1 << bit) != 0 {
                    return String::new();
                }
                match rec.get(n).and_then(|v| v.as_i()) {
                    Some(x) if hex => format!("{x:X}"),
                    Some(x) => x.to_string(),
                    None => String::new(),
                }
            };
            let arr = |n: &str, hex: bool| match rec.get(n) {
                Some(Val::Arr(a)) => a.iter().filter_map(|x| x.as_u()).map(|d| if hex { format!("{d:X}") } else { d.to_string() }).collect::<Vec<_>>().join(","),
                _ => String::new(),
            };
            let idx = |n: &str| indexes_of(rec.get(n)).iter().map(|d| d.to_string()).collect::<Vec<_>>().join(",");
            trim_tail(vec![
                u("TEST_NUM").to_string(),
                u("HEAD_NUM").to_string(),
                u("SITE_NUM").to_string(),
                pf,
                alarm,
                txt("VECT_NAM"),
                txt("TIME_SET"),
                ov("CYCL_CNT", 0, false),
                ov("REL_VADR", 1, true),
                ov("REPT_CNT", 2, false),
                ov("NUM_FAIL", 3, false),
                ov("XFAIL_AD", 4, false),
                ov("YFAIL_AD", 4, false),
                ov("VECT_OFF", 5, false),
                arr("RTN_INDX", false),
                arr("RTN_STAT", true),
                arr("PGM_INDX", false),
                arr("PGM_STAT", true),
                idx("FAIL_PIN"),
                txt("OP_CODE"),
                txt("TEST_TXT"),
                txt("ALARM_ID"),
                txt("PROG_TXT"),
                txt("RSLT_TXT"),
                match rec.u("PATG_NUM") { Some(255) | None => String::new(), Some(x) => x.to_string() },
                idx("SPIN_MAP"),
            ])
        }
        "PLR" => {
            let list = |n: &str, f: &dyn Fn(u64) -> String| match rec.get(n) {
                Some(Val::Arr(a)) => a.iter().filter_map(|x| x.as_u()).map(f).collect::<Vec<_>>().join(","),
                _ => String::new(),
            };
            let states = |chal: &str, char_: &str| -> String {
                let (Some(Val::Arr(l)), Some(Val::Arr(r))) = (rec.get(chal), rec.get(char_)) else {
                    return match rec.get(char_) {
                        Some(Val::Arr(r)) => r.iter().map(|x| text_out(x).chars().map(|c| c.to_string()).collect::<Vec<_>>().join(",")).collect::<Vec<_>>().join("/"),
                        _ => String::new(),
                    };
                };
                r.iter()
                    .enumerate()
                    .map(|(i, rv)| {
                        let rb = text_out(rv);
                        let lb = l.get(i).map(text_out).unwrap_or_default();
                        rb.chars().enumerate().map(|(k, c)| match lb.chars().nth(k) { Some(a) if a != ' ' => format!("{a}{c}"), _ => c.to_string() }).collect::<Vec<_>>().join(",")
                    })
                    .collect::<Vec<_>>()
                    .join("/")
            };
            trim_tail(vec![
                list("GRP_INDX", &|d| d.to_string()),
                list("GRP_MODE", &|d| format!("{d:X}")),
                list("GRP_RADX", &|d| match d { 2 => "B", 8 => "O", 10 => "D", 16 => "H", 20 => "S", _ => "" }.to_string()),
                states("PGM_CHAL", "PGM_CHAR"),
                states("RTN_CHAL", "RTN_CHAR"),
            ])
        }
        "GDR" => {
            let Some(Val::Raw(b)) = rec.get("GEN_DATA") else { return Vec::new() };
            let mut out = Vec::new();
            let mut p = 0usize;
            let n = rec.u("FLD_CNT").unwrap_or(0);
            for _ in 0..n {
                let Some(&code) = b.get(p) else { break };
                p += 1;
                let rd = |p: &mut usize, n: usize| -> u64 {
                    let mut v = 0u64;
                    for k in 0..n {
                        v |= (b.get(*p + k).copied().unwrap_or(0) as u64) << (8 * k);
                    }
                    *p += n;
                    v
                };
                match code {
                    0 => {}
                    1 => out.push(format!("U{}", rd(&mut p, 1))),
                    2 => out.push(format!("M{}", rd(&mut p, 2))),
                    3 => out.push(format!("B{}", rd(&mut p, 4))),
                    4 => out.push(format!("I{}", rd(&mut p, 1) as u8 as i8)),
                    5 => out.push(format!("S{}", rd(&mut p, 2) as u16 as i16)),
                    6 => out.push(format!("L{}", rd(&mut p, 4) as u32 as i32)),
                    7 => out.push(format!("F{}", f32::from_bits(rd(&mut p, 4) as u32))),
                    8 => out.push(format!("D{}", f64::from_bits(rd(&mut p, 8)))),
                    10 => {
                        let l = rd(&mut p, 1) as usize;
                        out.push(format!("T{}", b[p..(p + l).min(b.len())].iter().map(|&c| c as char).collect::<String>()));
                        p += l;
                    }
                    11 => {
                        let l = rd(&mut p, 1) as usize;
                        out.push(format!("X{}", b[p..(p + l).min(b.len())].iter().map(|x| format!("{x:02X}")).collect::<String>()));
                        p += l;
                    }
                    12 => {
                        let bits = rd(&mut p, 2) as usize;
                        let l = bits.div_ceil(8);
                        out.push(format!("Y{}", b[p..(p + l).min(b.len())].iter().map(|x| format!("{x:02X}")).collect::<String>()));
                        p += l;
                    }
                    13 => out.push(format!("N{}", rd(&mut p, 1))),
                    _ => break,
                }
            }
            out
        }
        n => {
            let table = SIMPLE.iter().find(|s| s.0 == n).map(|s| s.2).unwrap_or(&[]);
            trim_tail(table.iter().map(|a| field_out(rec, a)).collect())
        }
    }
}

/// Write records as ATDF. Records that ATDF does not define (the V4-2007 scan records, custom codes) cannot be written.
pub fn write(recs: &[Rec], order: Order, data: &[u8], rep: &mut Report) -> Vec<u8> {
    let mut out = String::new();
    for r in recs {
        if let Some(run) = &r.run {
            run.for_each(data, order, |x| write_one(&x, &mut out, rep));
        } else {
            write_one(&r.unpacked(order), &mut out, rep);
        }
    }
    out.chars().map(|c| c as u32 as u8).collect()
}

/// Whether ATDF can hold the record: ATDF has the STDF V4 records only.
pub fn has_form(r: &Rec) -> bool {
    r.def.is_some_and(|d| d.since == crate::layout::Since::V4) && !r.fields.is_empty()
}

/// Report a record that is left out of an ATDF file because ATDF cannot hold it.
pub(crate) fn no_form(r: &Rec, rep: &mut Report) {
    rep.add(Severity::Error, Some(r.at), &r.name(), None, "ATDF p.2-2", "record type has no ATDF form", Action::Dropped, None);
    rep.records_dropped += 1;
    rep.records_written = rep.records_written.saturating_sub(1);
}

fn write_one(r: &Rec, out: &mut String, rep: &mut Report) {
    let (Some(d), true) = (r.def, has_form(r)) else {
        no_form(r, rep);
        return;
    };
    let mut f = rec_to_fields(r);
    // ATDF has no way to write the field separator or a line break inside a field: each becomes a space.
    for (i, x) in f.iter_mut().enumerate() {
        if x.contains(['|', '\n', '\r']) {
            let was = std::mem::take(x);
            *x = was.replace(['|', '\n', '\r'], " ");
            rep.add(Severity::Warning, None, d.name, None, "ATDF p.1-4", format!("field {} holds {:?}; an ATDF field cannot hold \"|\" or a line break", i + 1, was), Action::Corrected, Some(format!("written as {:?}", x)));
        }
    }
    out.push_str(d.name);
    out.push(':');
    out.push_str(&f.join("|"));
    out.push('\n');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_round_trip() {
        let t = parse_time("8:14:59 23-JUL-1992").unwrap();
        assert_eq!(format_time(t), "8:14:59 23-JUL-1992");
        assert_eq!(parse_time("0:00:00 1-JAN-1970"), Some(0));
        assert!(parse_time("25:00:00 1-JAN-1990").is_none());
    }
}
