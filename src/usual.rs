//! Summary records a file usually holds but the spec does not require: HBR, SBR and TSR (STDF V4 p.23, p.25, p.43-44).
//!
//! A file without them is valid, so a repair adds them only when asked (`Options::add_summaries`). Everything they hold
//! is counted from the records in the file; nothing is invented:
//! * HBR and SBR: one all-sites record (HEAD_NUM 255) for each bin the PRRs use, with the number of parts. The pass/fail
//!   flag is P when every part in the bin passed by its PRR, F when every part failed, and a space (unknown) otherwise.
//!   Bin names are left empty: only the tester knows them.
//! * TSR: one all-sites record for each test in the PTRs, MPRs and FTRs, with the first test text as its name and the
//!   number of executions, failures and alarms. For a PTR test the lowest and highest result, their sum and the sum of
//!   their squares are computed from the valid results. Test time is not stated, because the file does not hold it.
//!
//! A record type the file already has, even for only some bins or tests, is left as it is.

use crate::check::new_rec;
use crate::record::{Order, Rec, Val};
use crate::report::{Action, Report, Severity};
use std::collections::BTreeMap;

const ALL: u64 = 255;
const NO_SOFT_BIN: u64 = 65535;
/// The highest bin number HBR and SBR can describe (STDF V4 p.23, p.25: 0 to 32767).
const MAX_BIN: u64 = 32767;

#[derive(Default)]
struct Bin {
    parts: u64,
    passed: u64,
    failed: u64,
}

impl Bin {
    fn flag(&self) -> &'static [u8] {
        if self.passed == self.parts {
            b"P"
        } else if self.failed == self.parts {
            b"F"
        } else {
            b" "
        }
    }
}

struct Test {
    typ: u8,
    num: u64,
    name: Vec<u8>,
    exec: u64,
    fail: u64,
    alarm: u64,
    n: u64,
    min: f64,
    max: f64,
    sum: f64,
    sqrs: f64,
}

#[derive(Default)]
struct Tally {
    has: [bool; 3],
    hard: BTreeMap<u64, Bin>,
    soft: BTreeMap<u64, Bin>,
    tests: Vec<Test>,
    index: BTreeMap<(u8, u64), usize>,
}

fn byte(r: &Rec, field: &str) -> Option<u8> {
    match r.get(field) {
        Some(Val::B(b)) | Some(Val::C(b)) => b.first().copied(),
        _ => None,
    }
}

impl Tally {
    fn add(&mut self, r: &Rec) {
        match r.kind() {
            "HBR" => self.has[0] = true,
            "SBR" => self.has[1] = true,
            "TSR" => self.has[2] = true,
            "PRR" => {
                let flg = byte(r, "PART_FLG").unwrap_or(0);
                let (failed, undecided) = (flg & 0x08 != 0, flg & 0x10 != 0);
                let count = |bins: &mut BTreeMap<u64, Bin>, b: u64| {
                    let e = bins.entry(b).or_default();
                    e.parts += 1;
                    if !undecided {
                        if failed {
                            e.failed += 1;
                        } else {
                            e.passed += 1;
                        }
                    }
                };
                if let Some(b) = r.u("HARD_BIN").filter(|&b| b <= MAX_BIN) {
                    count(&mut self.hard, b);
                }
                if let Some(b) = r.u("SOFT_BIN").filter(|&b| b != NO_SOFT_BIN && b <= MAX_BIN) {
                    count(&mut self.soft, b);
                }
            }
            kind @ ("PTR" | "MPR" | "FTR") => {
                let Some(num) = r.u("TEST_NUM") else { return };
                let typ = match kind {
                    "PTR" => b'P',
                    "MPR" => b'M',
                    _ => b'F',
                };
                let i = *self.index.entry((typ, num)).or_insert_with(|| {
                    self.tests.push(Test { typ, num, name: Vec::new(), exec: 0, fail: 0, alarm: 0, n: 0, min: f64::INFINITY, max: f64::NEG_INFINITY, sum: 0.0, sqrs: 0.0 });
                    self.tests.len() - 1
                });
                let t = &mut self.tests[i];
                if t.name.is_empty() {
                    if let Some(txt) = r.c("TEST_TXT").filter(|c| !c.is_empty()) {
                        t.name = txt.to_vec();
                    }
                }
                // TEST_FLG (STDF V4 p.45, p.51, p.55): bit 0 alarm, bit 1 result invalid, bit 4 not executed, bit 6 no
                // pass/fail indication, bit 7 failed.
                let f = byte(r, "TEST_FLG").unwrap_or(0);
                if f & 0x01 != 0 {
                    t.alarm += 1;
                }
                if f & 0x10 != 0 {
                    return;
                }
                t.exec += 1;
                if f & 0x40 == 0 && f & 0x80 != 0 {
                    t.fail += 1;
                }
                if typ == b'P' && f & 0x02 == 0 {
                    if let Some(Val::R(v)) = r.get("RESULT") {
                        if v.is_finite() {
                            t.n += 1;
                            t.min = t.min.min(*v);
                            t.max = t.max.max(*v);
                            t.sum += v;
                            t.sqrs += v * v;
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

fn bin_recs(name: &str, num: &str, cnt: &str, pf: &str, bins: &BTreeMap<u64, Bin>) -> Vec<Rec> {
    bins.iter()
        .map(|(&b, bin)| {
            let mut r = new_rec(name);
            r.set("HEAD_NUM", Val::U(ALL));
            r.set("SITE_NUM", Val::U(ALL));
            r.set(num, Val::U(b));
            r.set(cnt, Val::U(bin.parts));
            r.set(pf, Val::C(bin.flag().to_vec()));
            r
        })
        .collect()
}

fn tsr(t: &Test) -> Rec {
    let mut r = new_rec("TSR");
    r.set("HEAD_NUM", Val::U(ALL));
    r.set("SITE_NUM", Val::U(ALL));
    r.set("TEST_TYP", Val::C(vec![t.typ]));
    r.set("TEST_NUM", Val::U(t.num));
    r.set("EXEC_CNT", Val::U(t.exec));
    r.set("FAIL_CNT", Val::U(t.fail));
    r.set("ALRM_CNT", Val::U(t.alarm));
    r.set("TEST_NAM", Val::C(t.name.clone()));
    r.set("SEQ_NAME", Val::C(Vec::new()));
    r.set("TEST_LBL", Val::C(Vec::new()));
    // OPT_FLAG (STDF V4 p.44): bits 3, 6 and 7 are reserved and 1; bit 2 marks TEST_TIM invalid, and bits 0, 1, 4 and 5
    // mark the minimum, maximum, sum and sum of squares invalid when there were no valid results to compute them from.
    let stats = t.n > 0;
    let flag = 0xC8 | 0x04 | if stats { 0 } else { 0x33 };
    r.set("OPT_FLAG", Val::B(vec![flag]));
    r.set("TEST_TIM", Val::R(0.0));
    r.set("TEST_MIN", Val::R(if stats { t.min } else { 0.0 }));
    r.set("TEST_MAX", Val::R(if stats { t.max } else { 0.0 }));
    r.set("TST_SUMS", Val::R(if stats { t.sum } else { 0.0 }));
    r.set("TST_SQRS", Val::R(if stats { t.sqrs } else { 0.0 }));
    r
}

/// Add the HBRs, SBRs and TSRs the file has none of, counted from its records, just before the MRR.
pub fn add_missing(recs: &mut Vec<Rec>, data: &[u8], order: Order, rep: &mut Report) {
    let mut t = Tally::default();
    for r in recs.iter().filter(|r| !r.dead) {
        match &r.run {
            Some(run) => run.for_each(data, order, |x| t.add(&x.unpacked(order))),
            None => t.add(&r.unpacked(order)),
        }
    }
    let mut added: Vec<Rec> = Vec::new();
    let say = |rep: &mut Report, name: &str, spec: &str, n: usize, detail: String| {
        rep.add(Severity::Info, None, name, None, spec, format!("added at your request: {n} {name}, because the file had none"), Action::Synthesised, Some(detail));
        rep.records_synthesised += n as u64;
    };
    if !t.has[0] && !t.hard.is_empty() {
        let recs = bin_recs("HBR", "HBIN_NUM", "HBIN_CNT", "HBIN_PF", &t.hard);
        say(rep, "HBR", "STDF V4 p.23-24", recs.len(), "one all-sites HBR (head 255) for each hard bin, with its parts counted from the PRRs; HBIN_PF is P where every part in the bin passed, F where every part failed, and a space (unknown) otherwise; no bin names".into());
        added.extend(recs);
    }
    if !t.has[1] && !t.soft.is_empty() {
        let recs = bin_recs("SBR", "SBIN_NUM", "SBIN_CNT", "SBIN_PF", &t.soft);
        say(rep, "SBR", "STDF V4 p.25-26", recs.len(), "one all-sites SBR (head 255) for each soft bin, with its parts counted from the PRRs; SBIN_PF is P where every part in the bin passed, F where every part failed, and a space (unknown) otherwise; no bin names".into());
        added.extend(recs);
    }
    if !t.has[2] && !t.tests.is_empty() {
        let n = t.tests.len();
        say(rep, "TSR", "STDF V4 p.43-44", n, "one all-sites TSR (head 255) for each test: name from the first test text, executions, failures and alarms counted from the results; minimum, maximum, sum and sum of squares from the valid PTR results; test time marked not stated".into());
        added.extend(t.tests.iter().map(tsr));
    }
    if added.is_empty() {
        return;
    }
    let at = if recs.last().map(|r| r.is("MRR")).unwrap_or(false) { recs.len() - 1 } else { recs.len() };
    recs.splice(at..at, added);
}
