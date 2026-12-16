//! Split a file into several, or merge several into one. Both work on the repaired records, so every output is a
//! complete valid file: one FAR, one MIR, the summary records rebuilt from the parts it holds, one MRR.
//!
//! What is rebuilt, and how exactly:
//! * PCR: PART_CNT, GOOD_CNT and ABRT_CNT are counted from the PRRs (PART_FLG), per head and site, for the heads and sites
//!   the inputs' PCRs describe. RTST_CNT and FUNC_CNT are summed from the inputs when each states them, else not stated.
//! * HBR and SBR: counted from the PRRs for each bin, with the pass/fail flag and name of the inputs' records.
//! * TSR: merged inputs add their counts, minimum, maximum, sums and sums of squares; a split file keeps the test's
//!   identity and names but states none of the statistics, because a wafer's share cannot be read from the lot's totals.
//! * WRR: kept as the tester wrote it, with the wafer.
//! * MIR: the first input's, with the earliest START_T; MRR: the latest FINISH_T. An ATR records what was done.

use crate::check::Options;
use crate::record::{Order, Rec, Val};
use crate::{repair_bytes, Format};
use std::collections::HashMap;

const MISSING: u64 = 0xFFFF_FFFF;

/// One file's worth of repaired records (an input holding several files joined end to end gives several).
pub struct Source {
    pub name: String,
    pub order: Order,
    pub format: Format,
    /// The repair changed the input, so this is the repaired version.
    pub repaired: bool,
    recs: Vec<Rec>,
}

/// Read and repair `data`, holding every record so that parts can be moved. An unreadable input is an error.
pub fn load(name: &str, data: &[u8], format: Option<Format>) -> Result<Vec<Source>, String> {
    let format_in = format.unwrap_or_else(|| crate::detect_format(data));
    let opts = Options { fold_runs: false, ..Options::default() };
    let out = repair_bytes(name, data, Some(format_in), &opts);
    if let Some(f) = &out.report.fatal {
        return Err(f.clone());
    }
    let repaired = out.report.exit_code() == 1;
    let n = out.groups.len();
    Ok(out
        .groups
        .into_iter()
        .enumerate()
        .map(|(i, recs)| {
            // The summary records are read by value below, so hold their values.
            let recs = recs.into_iter().map(|r| if r.packed && matches!(r.kind(), "TSR" | "HBR" | "SBR") { r.unpacked(out.order).into_owned() } else { r }).collect();
            (i, recs)
        })
        .map(|(i, recs)| Source { name: if n > 1 { format!("{name}#{}", i + 1) } else { name.to_string() }, order: out.order, format: format_in, repaired, recs })
        .collect())
}

fn text(r: &Rec, f: &str) -> String {
    r.c(f).map(|b| crate::record::latin1(b).trim().to_string()).unwrap_or_default()
}

fn new_rec(name: &str) -> Rec {
    Rec::blank(crate::layout::by_name(name).expect("record in table"))
}

/// A source's records by role.
struct Parts<'a> {
    head: Vec<&'a Rec>,
    body: Vec<&'a Rec>,
    pcr: Vec<&'a Rec>,
    hbr: Vec<&'a Rec>,
    sbr: Vec<&'a Rec>,
    tsr: Vec<&'a Rec>,
    mrr: Option<&'a Rec>,
}

fn decompose(s: &Source) -> Parts<'_> {
    let first = s.recs.iter().position(|r| r.is("WIR") || r.is("PIR") || r.is("PRR")).unwrap_or(s.recs.len());
    let mut p = Parts { head: Vec::new(), body: Vec::new(), pcr: Vec::new(), hbr: Vec::new(), sbr: Vec::new(), tsr: Vec::new(), mrr: None };
    for (i, r) in s.recs.iter().enumerate() {
        match r.kind() {
            "PCR" => p.pcr.push(r),
            "HBR" => p.hbr.push(r),
            "SBR" => p.sbr.push(r),
            "TSR" => p.tsr.push(r),
            "MRR" => p.mrr = Some(r),
            _ if i < first => p.head.push(r),
            _ => p.body.push(r),
        }
    }
    p
}

fn is_identity(r: &Rec) -> bool {
    matches!(r.kind(), "FAR" | "ATR" | "VUR" | "MIR" | "RDR" | "SDR" | "WCR" | "PMR" | "PGR" | "PLR")
}

/// What a PRR says, read once.
struct Prr {
    head: u64,
    site: u64,
    flg: u64,
    hard: u64,
    soft: u64,
}

fn prrs(body: &[&Rec], order: Order) -> Vec<Prr> {
    body.iter()
        .filter(|r| r.is("PRR"))
        .map(|r| {
            let r = r.unpacked(order);
            let (head, site) = r.site_key();
            Prr { head, site, flg: r.get("PART_FLG").and_then(|v| if let Val::B(b) = v { b.first().map(|x| *x as u64) } else { None }).unwrap_or(0), hard: r.u("HARD_BIN").unwrap_or(0xFFFF), soft: r.u("SOFT_BIN").unwrap_or(0xFFFF) }
        })
        .collect()
}

fn matches(p: &Prr, key: (u64, u64)) -> bool {
    key.0 == 255 || (p.head == key.0 && (key.1 == 255 || p.site == key.1))
}

/// Separate parts by the key `by` gives: each record of `body` is assigned to a key by position.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum By {
    Wafer,
    Head,
}

fn head_of(r: &Rec) -> Option<u64> {
    r.idx("HEAD_NUM").map(|_| r.site_key().0)
}

/// The keys (in first-seen order) and the key of each body record.
fn assign(body: &[&Rec], by: By, order: Order) -> (Vec<String>, Vec<usize>) {
    let mut keys: Vec<String> = Vec::new();
    let mut of = Vec::with_capacity(body.len());
    let mut cur: HashMap<u64, usize> = HashMap::new();
    let mut last = 0usize;
    let key_of = |keys: &mut Vec<String>, k: String| -> usize {
        keys.iter().position(|x| *x == k).unwrap_or_else(|| {
            keys.push(k);
            keys.len() - 1
        })
    };
    for r in body {
        let ki = match (by, head_of(r)) {
            (By::Wafer, Some(h)) if r.is("WIR") => {
                let id = text(&r.unpacked(order), "WAFER_ID");
                let ki = key_of(&mut keys, id);
                cur.insert(h, ki);
                ki
            }
            (By::Wafer, Some(h)) => match cur.get(&h) {
                Some(&k) => k,
                None => key_of(&mut keys, String::new()),
            },
            (By::Head, Some(h)) => key_of(&mut keys, format!("head{h}")),
            (_, None) => {
                if keys.is_empty() {
                    key_of(&mut keys, String::new())
                } else {
                    last
                }
            }
        };
        if by == By::Wafer && r.is("WRR") {
            if let Some(h) = head_of(r) {
                cur.remove(&h);
            }
        }
        last = ki;
        of.push(ki);
    }
    (keys, of)
}

/// A file name part with the characters that are unsafe in file names replaced.
pub fn safe_name(s: &str) -> String {
    let t: String = s.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' }).collect();
    t.trim_matches('.').to_string()
}

fn extension(f: Format) -> &'static str {
    match f {
        Format::Stdf => "stdf",
        Format::Atdf => "atdf",
    }
}

fn unique_name(taken: &mut Vec<String>, base: String, ext: &str) -> String {
    let mut n = format!("{base}.{ext}");
    let mut k = 2;
    while taken.contains(&n) {
        n = format!("{base}_{k}.{ext}");
        k += 1;
    }
    taken.push(n.clone());
    n
}

/// One file made by a split or a merge.
pub struct Output {
    pub name: String,
    pub bytes: Vec<u8>,
    pub parts: u64,
    pub wafers: u64,
    /// What was rebuilt or left unstated, in plain words.
    pub notes: Vec<String>,
}

fn audit(now: Option<u32>, line: String) -> Option<Rec> {
    let t = now?;
    let mut a = new_rec("ATR");
    a.set("MOD_TIM", Val::U(t as u64));
    a.set("CMD_LINE", Val::C(line.into_bytes()));
    Some(a)
}

fn counted(prr: &[Prr], key: (u64, u64), pred: impl Fn(&Prr) -> bool) -> u64 {
    prr.iter().filter(|p| matches(p, key) && pred(p)).count() as u64
}

/// The summary records of an output, built from the parts it holds. `all` are the inputs it draws on.
fn summaries(prr: &[Prr], all: &[&Parts], whole: bool, notes: &mut Vec<String>) -> Vec<Rec> {
    let mut out = Vec::new();
    // PCR
    let mut keys: Vec<(u64, u64)> = Vec::new();
    for p in all {
        for r in &p.pcr {
            let k = r.site_key();
            if !keys.contains(&k) {
                keys.push(k);
            }
        }
    }
    if all.iter().any(|p| !p.pcr.is_empty()) || !prr.is_empty() {
        if keys.is_empty() {
            keys.push((255, 255));
        }
        for k in &keys {
            let mut r = new_rec("PCR");
            r.set("HEAD_NUM", Val::U(k.0));
            r.set("SITE_NUM", Val::U(k.1));
            r.set("PART_CNT", Val::U(counted(prr, *k, |_| true)));
            r.set("GOOD_CNT", Val::U(counted(prr, *k, |p| p.flg & 0x1C == 0)));
            r.set("ABRT_CNT", Val::U(counted(prr, *k, |p| p.flg & 0x04 != 0)));
            for f in ["RTST_CNT", "FUNC_CNT"] {
                // Summed from the inputs when every one states it; a part of a file's total cannot be read from the total.
                let mut sum = Some(0u64);
                for p in all {
                    let v = p.pcr.iter().find(|x| x.site_key() == *k).and_then(|x| x.u(f)).filter(|v| *v != MISSING);
                    sum = match (sum, v) {
                        (Some(a), Some(b)) if whole || all.len() > 1 => Some(a + b),
                        _ => None,
                    };
                }
                r.set(f, Val::U(sum.unwrap_or(MISSING)));
            }
            r.synthesised = true;
            out.push(r);
        }
        notes.push("PCR counts rebuilt from the parts in this file (retest and functional counts are kept only when every input states them)".into());
    }
    // HBR and SBR
    for (name, num, cnt, pf, nam, sel) in [("HBR", "HBIN_NUM", "HBIN_CNT", "HBIN_PF", "HBIN_NAM", true), ("SBR", "SBIN_NUM", "SBIN_CNT", "SBIN_PF", "SBIN_NAM", false)] {
        let mut keys: Vec<(u64, u64)> = Vec::new();
        let mut names: HashMap<u64, (Val, Val)> = HashMap::new();
        for p in all {
            for r in if sel { &p.hbr } else { &p.sbr } {
                let k = r.site_key();
                if !keys.contains(&k) {
                    keys.push(k);
                }
                if let (Some(n), Some(f), Some(m)) = (r.u(num), r.get(pf), r.get(nam)) {
                    names.entry(n).or_insert((f.clone(), m.clone()));
                }
            }
        }
        for k in &keys {
            let mut bins: Vec<u64> = prr.iter().filter(|p| matches(p, *k)).map(|p| if sel { p.hard } else { p.soft }).filter(|b| *b <= 32767).collect();
            bins.sort_unstable();
            bins.dedup();
            for b in bins {
                let n = counted(prr, *k, |p| (if sel { p.hard } else { p.soft }) == b);
                let mut r = new_rec(name);
                r.set("HEAD_NUM", Val::U(k.0));
                r.set("SITE_NUM", Val::U(k.1));
                r.set(num, Val::U(b));
                r.set(cnt, Val::U(n));
                if let Some((f, m)) = names.get(&b) {
                    r.set(pf, f.clone());
                    r.set(nam, m.clone());
                }
                r.synthesised = true;
                out.push(r);
            }
        }
        if !keys.is_empty() {
            notes.push(format!("{name} counts rebuilt from the parts in this file"));
        }
    }
    // TSR
    let mut order: Vec<(u64, u64, Vec<u8>, u64)> = Vec::new();
    let mut by_key: HashMap<(u64, u64, Vec<u8>, u64), Vec<&Rec>> = HashMap::new();
    for p in all {
        for r in &p.tsr {
            let (h, s) = r.site_key();
            let k = (h, s, r.c("TEST_TYP").map(|c| c.to_vec()).unwrap_or_default(), r.u("TEST_NUM").unwrap_or(0));
            if !by_key.contains_key(&k) {
                order.push(k.clone());
            }
            by_key.entry(k).or_default().push(r);
        }
    }
    let mut tsr_note = false;
    for k in order {
        let group = &by_key[&k];
        let mut r = group[0].clone();
        if whole && all.len() == 1 {
            out.push(r);
            continue;
        }
        tsr_note = true;
        let opt = |x: &Rec| x.get("OPT_FLAG").and_then(|v| if let Val::B(b) = v { b.first().copied() } else { None }).unwrap_or(0xFF);
        let stat = |f: &str| -> Option<u64> { group.iter().map(|x| x.u(f).filter(|v| *v != MISSING)).try_fold(0u64, |a, v| v.map(|v| a + v)) };
        for f in ["EXEC_CNT", "FAIL_CNT", "ALRM_CNT"] {
            r.set(f, Val::U(if group.len() > 1 { stat(f).unwrap_or(MISSING) } else { MISSING }));
        }
        let mut flag = 0xC8u8; // reserved bits 3, 6 and 7 are 1
        let valid = |x: &Rec, bit: u8| opt(x) & (1 << bit) == 0;
        let real = |x: &Rec, f: &str| match x.get(f) {
            Some(Val::R(v)) => Some(*v),
            _ => None,
        };
        let pick = |f: &str, bit: u8, min: bool| -> Option<f64> {
            group.iter().filter(|x| valid(x, bit)).filter_map(|x| real(x, f)).reduce(|a, b| if min { a.min(b) } else { a.max(b) })
        };
        let sum = |f: &str, bit: u8| -> Option<f64> { group.iter().map(|x| if valid(x, bit) { real(x, f) } else { None }).try_fold(0.0, |a, v| v.map(|v| a + v)) };
        if group.len() > 1 {
            for (f, bit, v) in [("TEST_MIN", 0u8, pick("TEST_MIN", 0, true)), ("TEST_MAX", 1, pick("TEST_MAX", 1, false)), ("TST_SUMS", 4, sum("TST_SUMS", 4)), ("TST_SQRS", 5, sum("TST_SQRS", 5))] {
                match v {
                    Some(v) => r.set(f, Val::R(v)),
                    None => {
                        r.set(f, Val::R(0.0));
                        flag |= 1 << bit;
                    }
                }
            }
            r.set("TEST_TIM", Val::R(0.0));
            flag |= 1 << 2;
        } else {
            for (f, bit) in [("TEST_MIN", 0u8), ("TEST_MAX", 1), ("TEST_TIM", 2), ("TST_SUMS", 4), ("TST_SQRS", 5)] {
                r.set(f, Val::R(0.0));
                flag |= 1 << bit;
            }
        }
        r.set("OPT_FLAG", Val::B(vec![flag]));
        r.repaired = true;
        out.push(r);
    }
    if tsr_note {
        notes.push(if all.len() > 1 { "TSR counts, minimum, maximum and sums added across the inputs; test time is not stated".into() } else { "TSR statistics are not stated: a wafer's share cannot be read from the lot's totals".into() });
    }
    out
}

fn finish_time(parts: &[&Parts], body: &[&Rec], order: Order) -> u64 {
    let wrr = body.iter().filter(|r| r.is("WRR")).filter_map(|r| r.unpacked(order).u("FINISH_T")).filter(|t| *t != 0).max();
    let mrr = parts.iter().filter_map(|p| p.mrr).filter_map(|m| m.u("FINISH_T")).filter(|t| *t != 0).max();
    mrr.into_iter().chain(wrr).max().unwrap_or(0)
}

fn write_out(recs: Vec<Rec>, order: Order, to: Format, notes: &mut Vec<String>) -> Vec<u8> {
    match to {
        Format::Stdf => {
            let mut rep = crate::report::Report::new("", "STDF");
            let out = crate::stdf::write(&recs, order, &[], &mut rep);
            if rep.records_dropped > 0 {
                notes.push(format!("{} record(s) too long for STDF (more than {} bytes) were left out", rep.records_dropped, crate::stdf::MAX_BODY));
            }
            out
        }
        Format::Atdf => {
            let mut rep = crate::report::Report::new("", "ATDF");
            let out = crate::atdf::write(&recs, order, &[], &mut rep);
            if rep.records_dropped > 0 {
                notes.push(format!("{} record(s) of a type ATDF cannot hold were left out", rep.records_dropped));
            }
            out
        }
    }
}

fn count_kind(body: &[&Rec], k: &str) -> u64 {
    body.iter().filter(|r| r.is(k)).count() as u64
}

/// What `split` would write for each key, with the parts and wafers in each.
pub fn split(src: &Source, by: By, to: Option<Format>, now: Option<u32>) -> Result<Vec<Output>, String> {
    let to = to.unwrap_or(src.format);
    let p = decompose(src);
    if p.body.is_empty() {
        return Err("the file holds no parts or wafers to split".into());
    }
    let (keys, of) = assign(&p.body, by, src.order);
    if by == By::Wafer && keys.iter().all(|k| k.is_empty()) {
        return Err("the file has no wafers (no WIR records); split by head instead".into());
    }
    let lot = safe_name(&text(p.head.iter().find(|r| r.is("MIR")).ok_or("the file has no MIR")?, "LOT_ID"));
    let lot = if lot.is_empty() { safe_name(src.name.rsplit('/').next().unwrap_or("lot")) } else { lot };
    let mut taken = Vec::new();
    let mut outs = Vec::new();
    for (ki, key) in keys.iter().enumerate() {
        let body: Vec<&Rec> = p.body.iter().zip(&of).filter(|(_, k)| **k == ki).map(|(r, _)| *r).collect();
        let label = if key.is_empty() { format!("part{}", ki + 1) } else { safe_name(key) };
        let name = unique_name(&mut taken, format!("{lot}_{label}"), extension(to));
        let prr = prrs(&body, src.order);
        let mut notes = Vec::new();
        let whole = body.len() == p.body.len();
        let sums = summaries(&prr, &[&p], whole, &mut notes);
        let mut recs: Vec<Rec> = Vec::new();
        let mut atr_done = false;
        for r in &p.head {
            if !atr_done && !r.is("FAR") && !r.is("ATR") {
                recs.extend(audit(now, format!("stdf-tools split by {}: {key_label}", if by == By::Wafer { "wafer" } else { "head" }, key_label = if key.is_empty() { name.clone() } else { key.clone() })));
                atr_done = true;
            }
            recs.push((*r).clone());
        }
        if !atr_done {
            recs.extend(audit(now, format!("stdf-tools split by {}", if by == By::Wafer { "wafer" } else { "head" })));
        }
        recs.extend(body.iter().map(|r| (*r).clone()));
        recs.extend(sums);
        let mut mrr = p.mrr.cloned().unwrap_or_else(|| new_rec("MRR"));
        mrr.set("FINISH_T", Val::U(finish_time(&[&p], &body, src.order)));
        recs.push(mrr);
        outs.push(Output { name, parts: prr.len() as u64, wafers: count_kind(&body, "WIR"), bytes: write_out(recs, src.order, to, &mut notes), notes });
    }
    if src.repaired {
        for o in &mut outs {
            o.notes.push("the input needed repair; its repaired version was split".into());
        }
    }
    Ok(outs)
}

/// One identity field of the lot, with each input's value.
pub struct FieldRow {
    pub field: &'static str,
    pub label: &'static str,
    pub values: Vec<String>,
    pub differs: bool,
}

pub struct MergeCheck {
    pub rows: Vec<FieldRow>,
    /// Reasons the merge cannot go ahead, in words.
    pub blockers: Vec<String>,
    pub warnings: Vec<String>,
    pub parts: u64,
    pub wafers: u64,
    /// The name the merged file would have.
    pub name: String,
}

const IDENTITY: [(&str, &str, bool); 6] =
    [("LOT_ID", "Lot", true), ("SBLOT_ID", "Sublot", false), ("PART_TYP", "Part type", true), ("JOB_NAM", "Job", true), ("NODE_NAM", "Node", false), ("TSTR_TYP", "Tester", false)];

fn wafer_ids(p: &Parts, order: Order) -> Vec<String> {
    p.body.iter().filter(|r| r.is("WIR")).map(|r| text(&r.unpacked(order), "WAFER_ID")).collect()
}

/// Whether the sources can be merged: the lot must be the same, and no wafer may be in two of them.
pub fn merge_check(srcs: &[&Source]) -> MergeCheck {
    let parts: Vec<Parts> = srcs.iter().map(|s| decompose(s)).collect();
    let mirs: Vec<Option<&Rec>> = parts.iter().map(|p| p.head.iter().copied().find(|r| r.is("MIR"))).collect();
    let mut rows = Vec::new();
    let (mut blockers, mut warnings) = (Vec::new(), Vec::new());
    for (field, label, blocks) in IDENTITY {
        let values: Vec<String> = mirs.iter().map(|m| m.map(|m| text(m, field)).unwrap_or_default()).collect();
        let differs = values.iter().any(|v| *v != values[0]);
        if differs {
            let i = values.iter().position(|v| *v != values[0]).unwrap_or(1);
            let msg = format!("{} and {} have different {}: {:?} and {:?}", srcs[0].name, srcs[i].name, label.to_lowercase(), values[0], values[i]);
            if blocks {
                blockers.push(msg);
            } else {
                warnings.push(format!("{msg}; the merged file uses the first file's"));
            }
        }
        rows.push(FieldRow { field, label, values, differs });
    }
    for (kind, why, blocks) in [
        ("WCR", "different wafer configurations (wafer size, die size or flat)", true),
        ("PMR", "different pin maps, which the test results refer to", true),
        ("PGR", "different pin groups", true),
        ("PLR", "different pin lists", true),
        ("SDR", "different site descriptions", false),
    ] {
        let sig = |p: &Parts, s: &Source| -> Vec<String> { p.head.iter().filter(|r| r.is(kind)).map(|r| format!("{:?}", r.unpacked(s.order).vals)).collect() };
        let first = sig(&parts[0], srcs[0]);
        for i in 1..srcs.len() {
            if sig(&parts[i], srcs[i]) != first {
                let msg = format!("{} and {} have {why}", srcs[0].name, srcs[i].name);
                if blocks {
                    blockers.push(msg);
                } else {
                    warnings.push(format!("{msg}; the first file's {kind} is kept"));
                }
            }
        }
    }
    let mut seen: HashMap<String, usize> = HashMap::new();
    for (i, (p, s)) in parts.iter().zip(srcs).enumerate() {
        for id in wafer_ids(p, s.order) {
            if id.is_empty() {
                continue;
            }
            match seen.get(&id) {
                Some(&j) if j != i => blockers.push(format!("the same wafer {id} is in {} and {}; merge never combines two runs of one wafer", srcs[j].name, srcs[i].name)),
                _ => {
                    seen.insert(id, i);
                }
            }
        }
    }
    blockers.dedup();
    let lot = rows.first().and_then(|r| r.values.first().cloned()).unwrap_or_default();
    let ext = extension(srcs[0].format);
    let name = format!("{}_merged.{ext}", if safe_name(&lot).is_empty() { "lot".to_string() } else { safe_name(&lot) });
    let n_parts = parts.iter().zip(srcs).map(|(p, s)| prrs(&p.body, s.order).len() as u64).sum();
    let n_wafers = parts.iter().map(|p| count_kind(&p.body, "WIR")).sum();
    MergeCheck { rows, blockers, warnings, parts: n_parts, wafers: n_wafers, name }
}

/// The sources as one file. Refuses when `merge_check` has blockers.
pub fn merge(srcs: &[&Source], to: Option<Format>, now: Option<u32>, name: Option<String>) -> Result<Output, String> {
    if srcs.is_empty() {
        return Err("nothing to merge".into());
    }
    let check = merge_check(srcs);
    if !check.blockers.is_empty() {
        return Err(check.blockers.join("; "));
    }
    let order = srcs[0].order;
    let to = to.unwrap_or(srcs[0].format);
    let parts: Vec<Parts> = srcs.iter().map(|s| decompose(s)).collect();
    let mut notes = Vec::new();
    let mut recs: Vec<Rec> = Vec::new();
    // Initial records: the first file's, with every file's ATRs after the FAR and then ours.
    // Records of a file in the other byte order are decoded, so that none is copied in its own order.
    let mut unknown = 0;
    let mut conv = |r: &Rec, s: &Source| -> Option<Rec> {
        let out = r.in_order(s.order, order);
        if out.is_none() {
            unknown += 1;
        }
        out
    };
    let atrs: Vec<Rec> = parts.iter().zip(srcs).flat_map(|(p, s)| p.head.iter().copied().filter(|r| r.is("ATR")).map(move |r| (r, s))).filter_map(|(r, s)| conv(r, s)).collect();
    for r in &parts[0].head {
        if r.is("ATR") {
            continue;
        }
        let mut r = (*r).clone();
        if r.is("FAR") {
            r.set("CPU_TYPE", Val::U(if order == Order::Be { 1 } else { 2 }));
            recs.push(r);
            recs.extend(atrs.iter().cloned());
            recs.extend(audit(now, format!("stdf-tools merge: {}", srcs.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join(", "))));
            continue;
        }
        if r.is("MIR") {
            let start = parts.iter().zip(srcs).filter_map(|(p, s)| p.head.iter().find(|x| x.is("MIR")).and_then(|x| x.unpacked(s.order).u("START_T"))).filter(|t| *t != 0).min();
            if let Some(t) = start {
                r.set("START_T", Val::U(t));
            }
        }
        recs.push(r);
    }
    // Records before the first wafer in later files that are not identity records travel with their wafers.
    for (i, (p, s)) in parts.iter().zip(srcs).enumerate() {
        if i > 0 {
            for r in p.head.iter().filter(|r| !is_identity(r)) {
                recs.extend(conv(r, s));
            }
        }
        for r in &p.body {
            recs.extend(conv(r, s));
        }
    }
    let body: Vec<&Rec> = parts.iter().flat_map(|p| p.body.iter().copied()).collect();
    // Parts from files with another byte order are read through each source's own order.
    let mut prr = Vec::new();
    for (p, s) in parts.iter().zip(srcs) {
        prr.extend(prrs(&p.body, s.order));
    }
    let all: Vec<&Parts> = parts.iter().collect();
    recs.extend(summaries(&prr, &all, parts.len() == 1, &mut notes));
    let mut mrr = parts[0].mrr.cloned().unwrap_or_else(|| new_rec("MRR"));
    let finish = parts.iter().zip(srcs).map(|(p, s)| finish_time(&[p], &p.body, s.order)).max().unwrap_or(0);
    mrr.set("FINISH_T", Val::U(finish));
    recs.push(mrr);
    for s in srcs {
        if s.repaired {
            notes.push(format!("{} needed repair; its repaired version was merged", s.name));
        }
    }
    if srcs.iter().any(|s| s.order != order) {
        notes.push("files with another byte order were converted to the first file's".into());
    }
    if unknown > 0 {
        notes.push(format!("{unknown} record(s) of an undefined type were left out: their bytes cannot be converted to the first file's byte order"));
    }
    Ok(Output { name: name.unwrap_or(check.name), parts: prr.len() as u64, wafers: count_kind(&body, "WIR"), bytes: write_out(recs, order, to, &mut notes), notes })
}
