//! Value checks per record, and the file-level order and pairing rules. Every finding names its spec page.

use crate::layout::{by_name, Since};
use crate::record::{Order, Rec, Val};
use crate::report::{Action, Report, Severity};
use std::collections::HashMap;

fn note(rep: &mut Report, rec: &Rec, field: Option<&str>, spec: &str, sev: Severity, problem: String, act: Action, detail: Option<String>) {
    rep.add(sev, if rec.synthesised { None } else { Some(rec.at) }, &rec.name(), field, spec, problem, act, detail);
}

fn bytes_of(v: Option<&Val>) -> Option<&[u8]> {
    match v {
        Some(Val::C(b)) | Some(Val::B(b)) => Some(b),
        _ => None,
    }
}

/// Replace a C*1 field that holds a value outside `allowed` with the spec's missing value (a space).
fn fix_char(rec: &mut Rec, field: &str, allowed: &dyn Fn(u8) -> bool, spec: &str, what: &str, rep: &mut Report) {
    let Some(b) = bytes_of(rec.get(field)).map(|b| b.to_vec()) else { return };
    let c = b.first().copied().unwrap_or(b' ');
    if c != b' ' && !allowed(c) {
        note(rep, rec, Some(field), spec, Severity::Warning, format!("{field} {:?} is not {what}", c as char), Action::Defaulted, Some("space (missing)".into()));
        rec.set(field, Val::C(b" ".to_vec()));
        rec.repaired = true;
    }
}

fn fix_bits(rec: &mut Rec, field: &str, clear: u8, set: u8, spec: &str, why: &str, rep: &mut Report) {
    let Some(b) = bytes_of(rec.get(field)).and_then(|b| b.first().copied()) else { return };
    let new = (b & !clear) | set;
    if new != b {
        note(rep, rec, Some(field), spec, Severity::Warning, format!("{field} {why}"), Action::Corrected, Some(format!("0x{b:02X} -> 0x{new:02X}")));
        rec.set(field, Val::B(vec![new]));
        rec.repaired = true;
    }
}

/// Per-record value checks. Repairs only where the spec says what the value should be.
pub fn check_values(rec: &mut Rec, rep: &mut Report) {
    let Some(def) = rec.def else { return };
    let spec = def.spec;
    let name = def.name;

    // Floating point values must be finite numbers.
    for i in 0..rec.fields.len() {
        if let Some(Val::R(x)) = &rec.vals[i] {
            if !x.is_finite() {
                let fname = rec.fields[i].name;
                if let Some((flag, bit)) = crate::record::flag_bit(name, fname) {
                    note(rep, rec, Some(fname), spec, Severity::Error, "value is not a finite number".into(), Action::Defaulted, Some("value set to 0 and its invalid flag set".into()));
                    rec.vals[i] = Some(Val::R(0.0));
                    if let Some(Val::B(b)) = rec.get(flag).cloned() {
                        rec.set(flag, Val::B(vec![b[0] | (1 << bit)]));
                    }
                    rec.repaired = true;
                } else {
                    note(rep, rec, Some(fname), spec, Severity::Error, "value is not a finite number; the spec has no encoding to mark it missing".into(), Action::Kept, None);
                }
            }
        }
    }

    match name {
        "FAR" => {
            if let Some(v) = rec.u("STDF_VER") {
                if v != 4 {
                    note(rep, rec, Some("STDF_VER"), spec, Severity::Error, format!("STDF_VER {v}: this tool reads STDF version 4 only"), Action::Kept, None);
                }
            }
        }
        "MIR" => {
            if let Some(b) = bytes_of(rec.get("MODE_COD")).and_then(|b| b.first().copied()) {
                let ok = b"ACDEMPQ ".contains(&b) || b.is_ascii_digit();
                if !ok {
                    note(rep, rec, Some("MODE_COD"), spec, Severity::Warning, format!("MODE_COD {:?} is not a defined code (A C D E M P Q, 0-9 for customers)", b as char), Action::Kept, None);
                }
            }
            for f in ["PROT_COD", "CMOD_COD"] {
                fix_char(rec, f, &|c| c.is_ascii_digit() || c.is_ascii_uppercase(), spec, "0-9 or A-Z", rep);
            }
        }
        "MRR" => fix_char(rec, "DISP_COD", &|c| c.is_ascii_digit() || c.is_ascii_uppercase(), spec, "0-9 or A-Z", rep),
        "HBR" | "SBR" => {
            let (num, pf) = if name == "HBR" { ("HBIN_NUM", "HBIN_PF") } else { ("SBIN_NUM", "SBIN_PF") };
            fix_char(rec, pf, &|c| c == b'P' || c == b'F', spec, "P, F or a space", rep);
            if let Some(n) = rec.u(num) {
                if n > 32767 {
                    note(rep, rec, Some(num), spec, Severity::Error, format!("{num} {n} is above the legal maximum 32767"), Action::Kept, None);
                }
            }
        }
        "PMR" => {
            if let Some(n) = rec.u("PMR_INDX") {
                if !(1..=32767).contains(&n) {
                    note(rep, rec, Some("PMR_INDX"), spec, Severity::Error, format!("PMR_INDX {n} is outside 1-32767"), Action::Kept, None);
                }
            }
        }
        "PGR" => {
            if let Some(n) = rec.u("GRP_INDX") {
                if n < 32768 {
                    note(rep, rec, Some("GRP_INDX"), spec, Severity::Error, format!("GRP_INDX {n} is outside 32768-65535"), Action::Kept, None);
                }
            }
        }
        "PLR" => {
            if rec.u("GRP_CNT") == Some(0) {
                note(rep, rec, Some("GRP_CNT"), spec, Severity::Error, "GRP_CNT must be greater than zero".into(), Action::Kept, None);
            }
        }
        "WCR" => {
            if let Some(u) = rec.u("WF_UNITS") {
                if u > 4 {
                    note(rep, rec, Some("WF_UNITS"), spec, Severity::Warning, format!("WF_UNITS {u} is not 0-4"), Action::Defaulted, Some("0 (unknown units)".into()));
                    rec.set("WF_UNITS", Val::U(0));
                    rec.repaired = true;
                }
            }
            fix_char(rec, "WF_FLAT", &|c| b"UDLR".contains(&c), spec, "U, D, L, R or a space", rep);
            fix_char(rec, "POS_X", &|c| b"LR".contains(&c), spec, "L, R or a space", rep);
            fix_char(rec, "POS_Y", &|c| b"UD".contains(&c), spec, "U, D or a space", rep);
        }
        "PRR" => {
            fix_bits(rec, "PART_FLG", 0xE0, 0, spec, "bits 5-7 are reserved and must be 0", rep);
            if let Some(f) = rec.u("PART_FLG") {
                if f & 3 == 3 {
                    note(rep, rec, Some("PART_FLG"), spec, Severity::Warning, "bits 0 and 1 are both set; only one may be".into(), Action::Kept, Some("which one was meant cannot be known".into()));
                }
            }
            if let Some(n) = rec.u("HARD_BIN") {
                if n > 32767 {
                    note(rep, rec, Some("HARD_BIN"), spec, Severity::Error, format!("HARD_BIN {n} is above the legal maximum 32767"), Action::Kept, None);
                }
            }
            if let Some(n) = rec.u("SOFT_BIN") {
                if n > 32767 && n != 65535 {
                    note(rep, rec, Some("SOFT_BIN"), spec, Severity::Error, format!("SOFT_BIN {n} is above 32767 and is not the missing value 65535"), Action::Kept, None);
                }
            }
            for f in ["X_COORD", "Y_COORD"] {
                if let Some(v) = rec.i(f) {
                    // -32768 is the missing value; every other i16 is in -32767..32767.
                    let _ = v;
                }
            }
        }
        "TSR" => {
            let allowed: &dyn Fn(u8) -> bool = &|c| b"PFM".contains(&c);
            fix_char(rec, "TEST_TYP", allowed, spec, "P, F, M or a space", rep);
            fix_bits(rec, "OPT_FLAG", 0, 0b1100_1000, spec, "reserved bits 3, 6 and 7 must be 1", rep);
        }
        "PTR" => {
            fix_bits(rec, "OPT_FLAG", 0, 0b0000_0010, spec, "reserved bit 1 must be 1", rep);
            not_executed_parm(rec, rep);
        }
        "MPR" => {
            fix_bits(rec, "TEST_FLG", 0b0000_0010, 0, spec, "bit 1 is reserved and must be 0", rep);
            not_executed_parm(rec, rep);
        }
        "FTR" => {
            fix_bits(rec, "TEST_FLG", 0b0000_0010, 0, spec, "bit 1 is reserved and must be 0", rep);
            fix_bits(rec, "OPT_FLAG", 0, 0b1100_0000, spec, "reserved bits 6-7 must be 1", rep);
            fix_dn(rec, "FAIL_PIN", rep);
            fix_dn(rec, "SPIN_MAP", rep);
        }
        _ => {}
    }
}

/// "If the PTR is not associated with a test execution, bit 4 of TEST_FLG must be set and PARM_FLG must be zero."
fn not_executed_parm(rec: &mut Rec, rep: &mut Report) {
    let spec = rec.def.unwrap().spec;
    if let (Some(t), Some(p)) = (rec.u("TEST_FLG"), rec.u("PARM_FLG")) {
        if t & 0x10 != 0 && p != 0 {
            note(rep, rec, Some("PARM_FLG"), spec, Severity::Warning, "test not executed (TEST_FLG bit 4) but PARM_FLG is not zero".into(), Action::Corrected, Some("PARM_FLG set to 0".into()));
            rec.set("PARM_FLG", Val::B(vec![0]));
            rec.repaired = true;
        }
    }
}

/// "Unused bits at the high order end of the last byte must be zero" (V4 p.9).
fn fix_dn(rec: &mut Rec, field: &str, rep: &mut Report) {
    let spec = rec.def.unwrap().spec;
    if let Some(Val::D(bits, bytes)) = rec.get(field).cloned() {
        if bits % 8 != 0 {
            if let Some(last) = bytes.last() {
                let keep = (1u16 << (bits % 8)) as u8 - 1;
                if last & !keep != 0 {
                    let mut nb = bytes.clone();
                    *nb.last_mut().unwrap() &= keep;
                    note(rep, rec, Some(field), spec, Severity::Warning, "unused high bits of the last byte are not zero".into(), Action::Corrected, Some("cleared".into()));
                    rec.set(field, Val::D(bits, nb));
                    rec.repaired = true;
                }
            }
        }
    }
}

#[derive(Clone)]
pub struct Options {
    /// Create records the spec requires but the file lacks (MIR, PCR, MRR, PIR/PRR and WIR/WRR partners). A missing FAR
    /// is added whatever this says: the file cannot be read without one.
    pub synthesise: bool,
    /// Drop records whose type the spec does not define.
    pub drop_unknown: bool,
    /// A part whose PIR has no PRR: drop its records instead of closing it with a placeholder PRR.
    pub drop_unclosed_parts: bool,
    /// Write an Audit Trail Record when anything was changed. The value is MOD_TIM.
    pub audit_time: Option<u32>,
    pub tool_name: String,
    /// Changes made before this run (edits), to be named in the audit record with the run's own.
    pub earlier: Vec<(Action, String, Option<String>)>,
    /// Lot and wafer values to set in the repaired file. A value that cannot be set is fatal: no file is made.
    pub edits: Option<crate::set::Sets>,
    /// Output format; `None` keeps the input's format.
    pub to: Option<crate::Format>,
    /// Leave clean, well-paired parts in the input instead of holding their records. On unless a test turns it off.
    pub fold_runs: bool,
    /// Add the HBRs, SBRs and TSRs the file has none of, counted from its parts and results. The spec does not require
    /// them, so this is off unless asked for.
    pub add_summaries: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options { synthesise: true, drop_unknown: false, drop_unclosed_parts: false, audit_time: None, tool_name: format!("stdf-tools {}", env!("CARGO_PKG_VERSION")), to: None, fold_runs: true, add_summaries: false, earlier: Vec::new(), edits: None }
    }
}

pub(crate) fn new_rec(name: &str) -> Rec {
    Rec::blank(by_name(name).expect("record in table"))
}

fn syn(rep: &mut Report, rec: &Rec, spec: &str, problem: &str, detail: &str) {
    rep.add(Severity::Error, None, &rec.name(), None, spec, problem, Action::Synthesised, Some(detail.to_string()));
}

const SPEC_ORDER: &str = "STDF V4 p.14";

fn is_initial(name: &str) -> bool {
    matches!(name, "FAR" | "ATR" | "VUR" | "MIR" | "RDR" | "SDR")
}

/// Put the records in the order the spec requires and make the pairs and the required records complete.
pub fn repair_sequence(mut recs: Vec<Rec>, order: Order, opts: &Options, rep: &mut Report) -> Vec<Rec> {
    let spec_ord = SPEC_ORDER;

    // Unknown types.
    if opts.drop_unknown {
        let before = recs.len();
        recs.retain(|r| r.def.is_some() || r.typ >= 200 || r.sub >= 200);
        if recs.len() != before {
            rep.records_dropped += (before - recs.len()) as u64;
            rep.add(Severity::Warning, None, "-", None, "STDF V4 p.6-7", format!("{} record(s) of undefined type dropped", before - recs.len()), Action::Dropped, None);
        }
    }

    // ---- FAR: exactly one, first --------------------------------------------------------------------------------
    let cpu = if order == Order::Be { 1 } else { 2 };
    let mut far_at: Vec<usize> = recs.iter().enumerate().filter(|(_, r)| r.is("FAR")).map(|(i, _)| i).collect();
    if far_at.is_empty() {
        let mut f = new_rec("FAR");
        f.set("CPU_TYPE", Val::U(cpu));
        f.set("STDF_VER", Val::U(4));
        syn(rep, &f, "STDF V4 p.14, p.16", "the file has no FAR (the first record must be a FAR)", &format!("CPU_TYPE {cpu} from the byte order, STDF_VER 4"));
        recs.insert(0, f);
        rep.records_synthesised += 1;
    } else {
        // Extra FARs.
        for &i in far_at.iter().skip(1).rev() {
            rep.add(Severity::Error, Some(recs[i].at), "FAR", None, "STDF V4 p.14", "more than one FAR in the file", Action::Dropped, Some("only the first is kept".into()));
            recs.remove(i);
            rep.records_dropped += 1;
        }
        far_at.truncate(1);
        if far_at[0] != 0 {
            let r = recs.remove(far_at[0]);
            rep.add(Severity::Error, Some(r.at), "FAR", None, "STDF V4 p.14, p.16", "the FAR is not the first record", Action::Moved, Some("moved to the start".into()));
            recs.insert(0, r);
            recs[0].repaired = true;
        }
        if recs[0].u("CPU_TYPE").map(|c| c == 1 || c == 2) == Some(true) && recs[0].u("CPU_TYPE") != Some(cpu) {
            // Already reported while detecting the byte order; make the record agree.
            recs[0].set("CPU_TYPE", Val::U(cpu));
            recs[0].repaired = true;
        }
    }

    // ---- Initial sequence: FAR, ATRs, VUR, MIR, RDR, SDRs --------------------------------------------------------
    let uses_2007 = recs.iter().any(|r| r.def.map(|d| d.since == Since::V4_2007 && d.name != "VUR").unwrap_or(false));
    if uses_2007 && !recs.iter().any(|r| r.is("VUR")) && opts.synthesise {
        let mut v = new_rec("VUR");
        v.set("UPD_NAM", Val::C(b"V4-2007".to_vec()));
        syn(rep, &v, "STDF V4-2007 p.27-28", "the file holds V4-2007 records but has no VUR", "UPD_NAM \"V4-2007\"");
        recs.insert(1, v);
        rep.records_synthesised += 1;
    }
    if !recs.iter().any(|r| r.is("MIR")) && opts.synthesise {
        let m = new_rec("MIR");
        syn(rep, &m, "STDF V4 p.14, p.18", "the file has no MIR", "required fields hold placeholders; they are not data from the lot");
        recs.insert(1, m);
        rep.records_synthesised += 1;
    }

    let take = take_name;

    let far = recs.remove(0);
    let atrs = take(&mut recs, "ATR");
    let vurs = take(&mut recs, "VUR");
    let mut mirs = take(&mut recs, "MIR");
    let mut rdrs = take(&mut recs, "RDR");
    let sdrs = take(&mut recs, "SDR");
    let rest = std::mem::take(&mut recs);

    // Exactly one MIR, one RDR, and at most one VUR.
    let mir_extra = mirs.split_off(mirs.len().min(1));
    for r in &mir_extra {
        rep.add(Severity::Error, Some(r.at), "MIR", None, "STDF V4 p.18, p.14", "more than one MIR in the file", Action::Dropped, Some("only the first is kept".into()));
        rep.records_dropped += 1;
    }
    let rdr_extra = rdrs.split_off(rdrs.len().min(1));
    for r in &rdr_extra {
        rep.add(Severity::Error, Some(r.at), "RDR", None, "STDF V4 p.32", "more than one RDR in the file (one per data stream)", Action::Dropped, Some("only the first is kept".into()));
        rep.records_dropped += 1;
    }
    let mut vurs = vurs;
    let vur_extra = vurs.split_off(vurs.len().min(1));
    for r in &vur_extra {
        rep.add(Severity::Error, Some(r.at), "VUR", None, "STDF V4-2007 p.28", "more than one VUR", Action::Dropped, Some("only the first is kept".into()));
        rep.records_dropped += 1;
    }

    // Report moves: compare the original order of the initial records with the required one.
    let mut out: Vec<Rec> = Vec::with_capacity(rest.len() + 8);
    out.push(far);
    out.extend(atrs);
    out.extend(vurs);
    out.extend(mirs);
    out.extend(rdrs);
    out.extend(sdrs);
    let initial_len = out.len();
    out.extend(rest);

    // Records that were not in the initial sequence but sat before a MIR need no special handling: they follow it now.
    // Order of initial records versus the input is reported through their offsets.
    let mut last_at = 0u64;
    for r in out.iter().take(initial_len) {
        if !r.synthesised {
            if r.at < last_at {
                rep.add(Severity::Error, Some(r.at), &r.name(), None, spec_ord, "record is out of place in the initial sequence (FAR, ATRs, VUR, MIR, RDR, SDRs)", Action::Moved, None);
            }
            last_at = last_at.max(r.at);
        }
    }
    // Any record other than the initial ones that sat before the MIR in the input.
    if let Some(mir_at) = out.iter().skip(1).find(|r| r.is("MIR")).map(|r| r.at) {
        for r in out.iter().skip(initial_len) {
            if !r.synthesised && r.at < mir_at && !is_initial(&r.name()) {
                rep.add(Severity::Error, Some(r.at), &r.name(), None, spec_ord, "record appears before the MIR; all other records follow the initial sequence", Action::Moved, None);
            }
        }
    }
    let mut recs = out;

    // SDR site groups are unique.
    let mut seen: HashMap<(u64, u64), u64> = HashMap::new();
    for r in recs.iter().filter(|r| r.is("SDR")) {
        let k = (r.u("HEAD_NUM").unwrap_or(0), r.u("SITE_GRP").unwrap_or(0));
        if let Some(prev) = seen.insert(k, r.at) {
            let _ = prev;
            rep.add(Severity::Warning, Some(r.at), "SDR", Some("SITE_GRP"), "STDF V4 p.33", format!("SITE_GRP {} is described by more than one SDR", k.1), Action::Kept, Some("the spec does not say which description applies, so all are left as written".into()));
        }
    }

    // ---- MRR: exactly one, last; PCR: at least one ---------------------------------------------------------------
    let mut mrrs = take(&mut recs, "MRR");
    if mrrs.len() > 1 {
        let n = mrrs.len() - 1;
        for r in mrrs.drain(..n) {
            rep.add(Severity::Error, Some(r.at), "MRR", None, "STDF V4 p.21", "more than one MRR in the file", Action::Dropped, Some("only the last is kept".into()));
            rep.records_dropped += 1;
        }
    }
    let mrr_moved = mrrs.first().map(|m| recs.iter().any(|r| !r.synthesised && r.at > m.at)).unwrap_or(false);
    if mrr_moved {
        let m = &mrrs[0];
        rep.add(Severity::Error, Some(m.at), "MRR", None, "STDF V4 p.21", "records follow the MRR; it must be the last record", Action::Moved, Some("moved to the end".into()));
    }

    // PIR/PRR and WIR/WRR pairing on the data records.
    let dropped = pair_parts(&mut recs, opts, rep);
    pair_wafers(&mut recs, opts, rep);
    check_counts(&mut recs, &dropped, rep);

    if !recs.iter().any(|r| r.is("PCR")) && opts.synthesise {
        let n: u64 = recs.iter().flat_map(|r| r.prr_tally()).map(|(_, n)| n).sum();
        let mut p = new_rec("PCR");
        p.set("HEAD_NUM", Val::U(255));
        p.set("SITE_NUM", Val::U(255));
        p.set("PART_CNT", Val::U(n));
        for f in ["RTST_CNT", "ABRT_CNT", "GOOD_CNT", "FUNC_CNT"] {
            p.set(f, Val::U(0xFFFF_FFFF));
        }
        syn(rep, &p, "STDF V4 p.22", "the file has no PCR (at least one is required)", &format!("summary PCR (head 255); PART_CNT {n} counted from the PRRs, the other counts marked missing"));
        rep.records_synthesised += 1;
        recs.push(p);
    }
    if mrrs.is_empty() && opts.synthesise {
        let m = new_rec("MRR");
        syn(rep, &m, "STDF V4 p.21", "the file has no MRR", "FINISH_T 0 (the spec's missing time)");
        rep.records_synthesised += 1;
        mrrs.push(m);
    }
    recs.extend(mrrs);

    // WCR: one per file.
    let wcrs: Vec<u64> = recs.iter().filter(|r| r.is("WCR")).map(|r| r.at).collect();
    for at in wcrs.iter().skip(1) {
        rep.add(Severity::Warning, Some(*at), "WCR", None, "STDF V4 p.39", "more than one WCR in the file (one per file)", Action::Kept, Some("the spec does not say which one applies, so all are left as written".into()));
    }

    // PMR indexes are never reused.
    let mut pmr: HashMap<u64, u64> = HashMap::new();
    for r in recs.iter().filter(|r| r.is("PMR")) {
        if let Some(i) = r.u("PMR_INDX") {
            if pmr.insert(i, r.at).is_some() {
                rep.add(Severity::Error, Some(r.at), "PMR", Some("PMR_INDX"), "STDF V4 p.27", format!("PMR_INDX {i} is used by more than one PMR"), Action::Kept, Some("the spec does not say which PMR is the right one, so all are left as written".into()));
            }
        }
    }

    recs
}

fn take_name(recs: &mut Vec<Rec>, name: &str) -> Vec<Rec> {
    let mut taken = Vec::new();
    let mut keep = Vec::with_capacity(recs.len());
    for r in recs.drain(..) {
        if r.is(name) {
            taken.push(r);
        } else {
            keep.push(r);
        }
    }
    *recs = keep;
    taken
}

fn site_key(r: &Rec) -> (u64, u64) {
    r.site_key()
}

/// Records the sequence checks never read a value from, apart from head and site: the bulk of a large file.
pub fn packable(r: &Rec) -> bool {
    matches!(r.kind(), "PIR" | "PRR" | "PTR" | "MPR" | "FTR" | "GDR" | "DTR" | "BPS" | "EPS" | "TSR" | "HBR" | "SBR")
}

fn pair_parts(recs: &mut Vec<Rec>, opts: &Options, rep: &mut Report) -> Vec<(u64, u64)> {
    let mut dropped: Vec<(u64, u64)> = Vec::new();
    if !opts.synthesise {
        return dropped;
    }
    let mut open: HashMap<(u64, u64), u64> = HashMap::new();
    // Where the first test record of a part with no PIR sits in `out`, so the missing PIR can go in front of it.
    let mut orphan: HashMap<(u64, u64), usize> = HashMap::new();
    let mut out: Vec<Rec> = Vec::with_capacity(recs.len());
    for r in recs.drain(..) {
        // Parts cannot stay open past the end of their wafer, or into the summary records (STDF V4 p.14).
        if matches!(r.kind(), "WIR" | "WRR" | "TSR" | "PCR" | "HBR" | "SBR" | "MRR") && !open.is_empty() {
            let mut left: Vec<_> = open.drain().map(|(k, _)| k).collect();
            left.sort();
            for k in left {
                orphan.remove(&k);
                close_part(k, &mut out, opts, rep, &mut dropped, "the PIR is never closed by a PRR before the wafer or the summary records");
            }
        }
        if r.is("PIR") {
            let k = site_key(&r);
            if open.remove(&k).is_some() {
                close_part(k, &mut out, opts, rep, &mut dropped, "a new PIR for the same head and site starts while the previous part has no PRR");
            }
            // Test records since the last part on this head and site, with no PRR after them: they belong to no part.
            if let Some(i) = orphan.remove(&k) {
                let n = out[i..].iter().filter(|x| matches!(x.kind(), "PTR" | "MPR" | "FTR") && site_key(x) == k && !x.is_default_only()).count();
                rep.add(Severity::Warning, Some(out[i].at), &out[i].name(), None, "STDF V4 p.45, p.51, p.55", format!("{n} test record(s) for head {} site {} sit between two parts, outside any PIR/PRR pair", k.0, k.1), Action::Kept, Some("no PIR or PRR says which part these belong to, so they are left as written".into()));
            }
            open.insert(k, r.at);
        } else if r.is("PRR") {
            let k = site_key(&r);
            if open.remove(&k).is_none() {
                let mut p = new_rec("PIR");
                p.set("HEAD_NUM", Val::U(k.0));
                p.set("SITE_NUM", Val::U(k.1));
                rep.add(Severity::Error, None, "PIR", None, "STDF V4 p.40", format!("PRR for head {} site {} has no PIR", k.0, k.1), Action::Synthesised, Some("PIR added in front of the part's first record".into()));
                rep.records_synthesised += 1;
                let at = orphan.remove(&k).unwrap_or(out.len());
                out.insert(at, p);
                for v in orphan.values_mut() {
                    if *v >= at {
                        *v += 1;
                    }
                }
            }
        } else if matches!(r.kind(), "PTR" | "MPR" | "FTR") {
            let k = site_key(&r);
            let default_only = r.is_default_only();
            if !open.contains_key(&k) && !default_only {
                orphan.entry(k).or_insert(out.len());
            }
        }
        out.push(r);
    }
    // Parts still open at the end of the data.
    let mut left: Vec<_> = open.into_keys().collect();
    left.sort();
    for k in left {
        close_part(k, &mut out, opts, rep, &mut dropped, "the PIR is never closed by a PRR");
    }
    for (k, _) in orphan {
        rep.add(Severity::Warning, None, "-", None, "STDF V4 p.45, p.51, p.55", format!("test records for head {} site {} are outside any PIR/PRR pair and no PRR follows", k.0, k.1), Action::Kept, Some("no PIR or PRR says which part these belong to, so they are left as written".into()));
    }
    out.retain(|r| !r.dead);
    *recs = out;
    dropped
}

/// Close a part that has no PRR: add a PRR that says so, or (with `drop_unclosed_parts`) drop the part's records.
fn close_part(k: (u64, u64), out: &mut Vec<Rec>, opts: &Options, rep: &mut Report, dropped: &mut Vec<(u64, u64)>, why: &str) {
    if !opts.drop_unclosed_parts {
        out.push(closing_prr(k, rep, why));
        return;
    }
    let Some(start) = out.iter().rposition(|r| r.is("PIR") && site_key(r) == k) else { return };
    dropped.push(k);
    let mut n = 0;
    for r in out[start..].iter_mut() {
        if !r.dead && matches!(r.kind(), "PIR" | "PTR" | "MPR" | "FTR") && site_key(r) == k {
            r.dead = true;
            n += 1;
        }
    }
    rep.records_dropped += n;
    rep.add(
        Severity::Error,
        None,
        "PIR",
        None,
        "STDF V4 p.40-42",
        format!("head {} site {}: {why}", k.0, k.1),
        Action::Dropped,
        Some(format!("the part's {n} record(s) were removed because it has no PRR and so no bin result")),
    );
}

fn closing_prr(k: (u64, u64), rep: &mut Report, why: &str) -> Rec {
    let mut p = new_rec("PRR");
    p.set("HEAD_NUM", Val::U(k.0));
    p.set("SITE_NUM", Val::U(k.1));
    // Bit 2: abnormal end of testing; bit 4: no pass/fail indication (V4 p.42).
    p.set("PART_FLG", Val::B(vec![0x14]));
    p.set("SOFT_BIN", Val::U(65535));
    p.set("X_COORD", Val::I(-32768));
    p.set("Y_COORD", Val::I(-32768));
    rep.add(
        Severity::Error,
        None,
        "PRR",
        None,
        "STDF V4 p.40-42",
        format!("head {} site {}: {why}", k.0, k.1),
        Action::Synthesised,
        Some("PRR added with 'abnormal end' and 'no pass/fail' flags; HARD_BIN 0 is a placeholder, not a bin result".into()),
    );
    rep.records_synthesised += 1;
    p
}

fn pair_wafers(recs: &mut Vec<Rec>, opts: &Options, rep: &mut Report) {
    if !opts.synthesise {
        return;
    }
    let mut open: HashMap<u64, (u64, u64)> = HashMap::new(); // head -> (site_grp, prr count at WIR)
    let mut prrs: HashMap<u64, u64> = HashMap::new(); // head -> PRRs seen
    let mut out: Vec<Rec> = Vec::with_capacity(recs.len());
    for r in recs.drain(..) {
        for ((h, _), n) in r.prr_tally() {
            *prrs.entry(h).or_default() += n;
        }
        if r.is("WIR") {
            let h = r.u("HEAD_NUM").unwrap_or(0);
            if let Some((grp, base)) = open.remove(&h) {
                let n = prrs.get(&h).copied().unwrap_or(0) - base;
                out.push(closing_wrr(h, grp, n, rep, "a new WIR starts on the same head while the previous wafer has no WRR"));
            }
            open.insert(h, (r.u("SITE_GRP").unwrap_or(255), prrs.get(&h).copied().unwrap_or(0)));
        } else if r.is("WRR") {
            let h = r.u("HEAD_NUM").unwrap_or(0);
            match open.remove(&h) {
                None => {
                    let w = new_wir(h, r.u("SITE_GRP").unwrap_or(255));
                    rep.add(Severity::Error, None, "WIR", None, "STDF V4 p.35", format!("WRR for head {h} has no WIR"), Action::Synthesised, Some("WIR added in front of the wafer's parts, START_T 0 (missing)".into()));
                    rep.records_synthesised += 1;
                    // The WIR opens the wafer, in front of its parts (V4 p.35): it goes before the run of part
                    // records that ends here.
                    let mut at = out.len();
                    while at > 0 && is_part_level(&out[at - 1], h) {
                        at -= 1;
                    }
                    out.insert(at, w);
                }
                Some((grp, _)) => {
                    if let Some(g) = r.u("SITE_GRP") {
                        if g != grp {
                            rep.add(Severity::Warning, Some(r.at), "WRR", Some("SITE_GRP"), "STDF V4 p.35-36", format!("SITE_GRP {g} differs from its WIR's {grp}; a WIR/WRR pair has the same HEAD_NUM and SITE_GRP"), Action::Kept, Some("either value may be the right one, so both are left as written".into()));
                        }
                    }
                }
            }
        }
        out.push(r);
    }
    let mut left: Vec<_> = open.into_iter().collect();
    left.sort();
    for (h, (grp, base)) in left {
        let n = prrs.get(&h).copied().unwrap_or(0) - base;
        out.push(closing_wrr(h, grp, n, rep, "the WIR is never closed by a WRR"));
    }
    *recs = out;
}

/// A record that belongs to the parts of a wafer on `head`: part and test records, or a stretch of them.
fn is_part_level(r: &Rec, head: u64) -> bool {
    if let Some(run) = &r.run {
        return run.prrs.iter().all(|((h, _), _)| *h == head);
    }
    match r.kind() {
        "PIR" | "PRR" | "PTR" | "MPR" | "FTR" => r.site_key().0 == head,
        "BPS" | "EPS" | "GDR" | "DTR" => true,
        _ => false,
    }
}

/// A WIR for a wafer that has none: START_T 0 (missing).
pub(crate) fn new_wir(head: u64, grp: u64) -> Rec {
    let mut w = new_rec("WIR");
    w.set("HEAD_NUM", Val::U(head));
    w.set("SITE_GRP", Val::U(grp));
    w.set("START_T", Val::U(0));
    w
}

/// A WRR for a wafer that has none: the parts counted, FINISH_T and the other counts missing.
pub(crate) fn new_wrr(head: u64, grp: u64, parts: u64) -> Rec {
    let mut w = new_rec("WRR");
    w.set("HEAD_NUM", Val::U(head));
    w.set("SITE_GRP", Val::U(grp));
    w.set("FINISH_T", Val::U(0));
    w.set("PART_CNT", Val::U(parts));
    for f in ["RTST_CNT", "ABRT_CNT", "GOOD_CNT", "FUNC_CNT"] {
        w.set(f, Val::U(0xFFFF_FFFF));
    }
    w
}

fn closing_wrr(head: u64, grp: u64, parts: u64, rep: &mut Report, why: &str) -> Rec {
    let w = new_wrr(head, grp, parts);
    rep.add(
        Severity::Error,
        None,
        "WRR",
        None,
        "STDF V4 p.35-37",
        format!("head {head}: {why}"),
        Action::Synthesised,
        Some(format!("WRR added; PART_CNT {parts} counted from the PRRs, other counts missing, FINISH_T 0 (missing)")),
    );
    rep.records_synthesised += 1;
    w
}

/// Run every check and repair. Returns the records to write.
/// `data` is the input the records were read from: a stretch of clean parts is read from it again when the summary
/// records are counted.
pub fn repair(recs: Vec<Rec>, data: &[u8], order: Order, opts: &Options, rep: &mut Report) -> Vec<Rec> {
    // Only this file's own issues count towards its audit trail record (several files may share one report).
    let first_issue = rep.issues.len();
    let mut recs = recs;
    for r in recs.iter_mut().filter(|r| !r.checked) {
        crate::record::complete(r, rep);
        check_values(r, rep);
    }
    let mut recs = repair_sequence(recs, order, opts, rep);
    if opts.add_summaries {
        crate::usual::add_missing(&mut recs, data, order, rep);
    }
    // Values the caller asked to set go in before the audit record, so that it names them.
    if let Some(sets) = &opts.edits {
        if let Err(e) = crate::set::apply(&mut recs, sets, order, opts.to.unwrap_or(crate::Format::Stdf), opts.synthesise, rep) {
            rep.fatal = Some(e);
        }
    }
    // Audit trail: the spec's own record for "any operation that alters the contents of the file" (V4 p.17).
    let mut changes = opts.earlier.clone();
    changes.extend(rep.issues[first_issue..].iter().filter(|i| i.action.changes_file()).map(|i| (i.action, i.rec.clone(), i.field.clone())));
    if !changes.is_empty() {
        if let Some(t) = opts.audit_time {
            let mut a = new_rec("ATR");
            a.set("MOD_TIM", Val::U(t as u64));
            a.set("CMD_LINE", Val::C(audit_line(&opts.tool_name, &changes).into_bytes()));
            a.synthesised = true;
            // The filter writes its ATR immediately after the FAR.
            recs.insert(1, a);
            rep.add(Severity::Info, None, "ATR", None, "STDF V4 p.17", "audit trail record added", Action::Synthesised, None);
            rep.records_synthesised += 1;
        }
    }
    recs
}

/// The command line of the audit record: what was done, to which records and fields, within the 255 bytes a C*n holds.
/// Values are not given.
pub(crate) fn audit_line(tool: &str, changes: &[(Action, String, Option<String>)]) -> String {
    const VERBS: [(&str, &[Action]); 8] = [
        ("added", &[Action::Synthesised]),
        ("removed", &[Action::Dropped]),
        ("shortened", &[Action::Truncated]),
        ("set", &[Action::Defaulted, Action::Derived, Action::Corrected]),
        ("placeholder in", &[Action::Placeholder]),
        ("moved", &[Action::Moved]),
        ("edited", &[Action::Edited]),
        ("deleted", &[Action::Deleted]),
    ];
    let mut items: Vec<(&str, String, usize)> = Vec::new();
    for (verb, actions) in VERBS {
        for (_, rec, field) in changes.iter().filter(|c| actions.contains(&c.0)) {
            let what = match field {
                _ if rec == "-" => "stray data".to_string(),
                Some(f) => format!("{rec}.{f}"),
                None => rec.clone(),
            };
            match items.iter_mut().find(|i| i.0 == verb && i.1 == what) {
                Some(i) => i.2 += 1,
                None => items.push((verb, what, 1)),
            }
        }
    }
    let mut line = format!("{tool}:");
    let mut last = "";
    for (at, (verb, what, n)) in items.iter().enumerate() {
        let lead = if *verb == last { ", ".to_string() } else { format!("{} {verb} ", if last.is_empty() { "" } else { ";" }) };
        let next = format!("{lead}{what}{}", if *n > 1 { format!(" x{n}") } else { String::new() });
        // Room is kept for saying how many are left out.
        if line.len() + next.len() > 235 {
            line.push_str(&format!("; and {} more", items.len() - at));
            break;
        }
        line.push_str(&next);
        last = verb;
    }
    line
}

/// WRR and PCR part counts against the PRRs that are in the file (STDF V4 p.22, p.36). A count that is higher by exactly
/// the number of parts this run dropped is lowered to match; any other difference is reported and left alone, because the
/// file may count parts that were written to another file.
fn check_counts(recs: &mut [Rec], dropped: &[(u64, u64)], rep: &mut Report) {
    const MISSING: u64 = 0xFFFF_FFFF;
    let prr_keys: Vec<((u64, u64), u64)> = recs.iter().flat_map(|r| r.prr_tally()).collect();
    let mut by_head_left: HashMap<u64, u64> = HashMap::new();
    for k in dropped {
        *by_head_left.entry(k.0).or_default() += 1;
    }
    let mut wafer_prrs: HashMap<u64, u64> = HashMap::new();
    for r in recs.iter_mut() {
        if r.is("WIR") {
            wafer_prrs.insert(r.u("HEAD_NUM").unwrap_or(0), 0);
        } else if r.is("PRR") || r.run.is_some() {
            for ((h, _), n) in r.prr_tally() {
                *wafer_prrs.entry(h).or_default() += n;
            }
        } else if r.is("WRR") {
            let h = r.u("HEAD_NUM").unwrap_or(0);
            let actual = wafer_prrs.get(&h).copied().unwrap_or(0);
            let Some(v) = r.u("PART_CNT").filter(|v| *v != MISSING) else { continue };
            if v == actual {
                continue;
            }
            let left = by_head_left.entry(h).or_default();
            if v > actual && v - actual <= *left {
                *left -= v - actual;
                r.set("PART_CNT", Val::U(actual));
                r.repaired = true;
                rep.add(Severity::Warning, Some(r.at), "WRR", Some("PART_CNT"), "STDF V4 p.36", format!("PART_CNT {v} counted parts that were dropped; the wafer has {actual} PRR(s)"), Action::Corrected, Some(format!("set to {actual}")));
            } else {
                rep.add(Severity::Warning, Some(r.at), "WRR", Some("PART_CNT"), "STDF V4 p.36", format!("PART_CNT {v} but the wafer has {actual} PRR(s) for head {h}"), Action::Kept, Some("the count or the PRRs may be wrong, and the file does not say which, so both are left as written".into()));
            }
        }
    }
    let mut left: Vec<(u64, u64)> = dropped.to_vec();
    for r in recs.iter_mut().filter(|r| r.is("PCR")) {
        let (h, st) = site_key(r);
        // HEAD_NUM 255 is the summary for all test sites, whatever SITE_NUM holds (STDF V4 p.22).
        let matches = |k: &(u64, u64)| h == 255 || (k.0 == h && (st == 255 || k.1 == st));
        let actual: u64 = prr_keys.iter().filter(|(k, _)| matches(k)).map(|(_, n)| n).sum();
        let Some(v) = r.u("PART_CNT").filter(|v| *v != MISSING) else { continue };
        if v == actual {
            continue;
        }
        let mine: Vec<usize> = left.iter().enumerate().filter(|(_, k)| matches(k)).map(|(i, _)| i).collect();
        if v > actual && v - actual <= mine.len() as u64 {
            for i in mine.iter().take((v - actual) as usize).rev() {
                left.remove(*i);
            }
            r.set("PART_CNT", Val::U(actual));
            r.repaired = true;
            rep.add(Severity::Warning, Some(r.at), "PCR", Some("PART_CNT"), "STDF V4 p.22", format!("PART_CNT {v} counted parts that were dropped; the file has {actual} PRR(s) for this head and site"), Action::Corrected, Some(format!("set to {actual}")));
        } else {
            rep.add(Severity::Warning, Some(r.at), "PCR", Some("PART_CNT"), "STDF V4 p.22", format!("PART_CNT {v} but the file has {actual} PRR(s) for head {h} site {st}"), Action::Kept, Some("the count or the PRRs may be wrong, and the file does not say which, so both are left as written".into()));
        }
    }
}

/// Several files joined end to end become several groups of records (STDF V4 p.14: a file has one FAR, one MIR and one MRR).
/// A new file starts at a FAR that looks real (CPU_TYPE 1 or 2, STDF_VER 4) when the file before it has ended with its MRR or
/// the FAR is followed by a MIR, and at a MIR when the file before it already has its MRR. Anything else is left for the
/// ordinary repair, which drops a stray second FAR or MIR.
pub fn split_streams(recs: Vec<Rec>, rep: &mut Report) -> Vec<Vec<Rec>> {
    let mut groups: Vec<Vec<Rec>> = vec![Vec::new()];
    // What the current file holds so far, tracked as records go in so the whole input is read once.
    let (mut has_mrr, mut has_head) = (false, false);
    let next_mir: Vec<bool> = (0..recs.len()).map(|i| recs.get(i + 1).map(|n| n.is("MIR")).unwrap_or(false)).collect();
    for (i, r) in recs.into_iter().enumerate() {
        let real_far = r.is("FAR") && matches!(r.u("CPU_TYPE"), Some(1) | Some(2)) && r.u("STDF_VER") == Some(4);
        let started = groups.last().map(|g| !g.is_empty()).unwrap_or(false);
        let starts = started && ((real_far && (has_mrr || next_mir[i]) && has_head) || (r.is("MIR") && has_mrr));
        if starts {
            rep.add(
                Severity::Info,
                Some(r.at),
                &r.name(),
                None,
                "STDF V4 p.14",
                format!("file {} starts here; the input holds several files joined end to end", groups.len() + 1),
                Action::Noted,
                Some("written as a separate file".into()),
            );
            groups.push(Vec::new());
            has_mrr = false;
            has_head = false;
        }
        has_mrr |= r.is("MRR");
        has_head |= r.is("MIR") || r.is("FAR");
        groups.last_mut().unwrap().push(r);
    }
    groups
}
