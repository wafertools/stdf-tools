//! Leaving clean, well-paired parts in the input instead of holding their records.

use crate::record::{Rec, RunInfo};

/// Collects the records as they are read. A part that opens and closes cleanly, with only its own test records in
/// between, is not kept: the bytes it covers are recorded as one stretch instead.
pub(crate) struct Sink {
    recs: Vec<Rec>,
    fold: bool,
    /// STDF records are packed down to their bytes before they get here; ATDF records are held whole.
    packed_only: bool,
    atdf: Option<(char, bool)>,
    /// Records of parts that are still open, packed, in input order. Bounded: past `PENDING_MAX` they are kept one by one.
    /// A touchdown on many sites holds every site's tests between its PIRs and PRRs (128 sites of 20,000 tests is 2.5 million
    /// records), so the bound is high: held records are kept either way, and a low bound only stops a wide lot from folding.
    pending: Vec<Rec>,
    pending_end: usize,
    pend_start: usize,
    open: Vec<(u64, u64)>,
    run: Option<RunInfo>,
    /// What the part pairing will believe about the records kept one by one: parts it will see open, and sites that have
    /// test records with no PIR. A stretch is only left in the input while both are empty, so that the pairing, which
    /// does not see inside a stretch, gets the same answer it would get from the records themselves.
    ind_open: Vec<(u64, u64)>,
    orphans: Vec<(u64, u64)>,
}

const PENDING_MAX: usize = 5_000_000;

impl Sink {
    pub(crate) fn new(fold: bool, packed_only: bool, atdf: Option<(char, bool)>) -> Sink {
        Sink { recs: Vec::new(), fold, packed_only, atdf, pend_start: 0, pending: Vec::new(), pending_end: 0, open: Vec::new(), run: None, ind_open: Vec::new(), orphans: Vec::new() }
    }

    fn clean(&self) -> bool {
        self.ind_open.is_empty() && self.orphans.is_empty()
    }

    /// Keep a record on its own, and note what that does to the pairing state.
    fn push_ind(&mut self, rec: Rec) {
        let site = rec.site_key();
        match rec.kind() {
            "PIR" => {
                if !self.ind_open.contains(&site) {
                    self.ind_open.push(site);
                }
                self.orphans.retain(|s| *s != site);
            }
            "PRR" => {
                self.ind_open.retain(|s| *s != site);
                self.orphans.retain(|s| *s != site);
            }
            "PTR" | "MPR" | "FTR" => {
                if !rec.is_default_only() && !self.ind_open.contains(&site) && !self.orphans.contains(&site) {
                    self.orphans.push(site);
                }
            }
            "WIR" | "WRR" | "TSR" | "PCR" | "HBR" | "SBR" | "MRR" => {
                let open = std::mem::take(&mut self.ind_open);
                self.orphans.retain(|s| !open.contains(s));
            }
            _ => {}
        }
        self.recs.push(rec);
    }

    fn emit_run(&mut self) {
        if let Some(r) = self.run.take() {
            self.recs.push(Rec::run(r));
        }
    }

    /// Give up on folding what is pending: keep those records one by one, after the stretch that precedes them.
    fn flush_pending(&mut self) {
        self.emit_run();
        for r in std::mem::take(&mut self.pending) {
            self.push_ind(r);
        }
        self.open.clear();
    }

    /// Every part in `pending` is closed: add its bytes to the stretch.
    fn fold_pending(&mut self) {
        let Some(first_at) = self.pending.first().map(|r| r.at) else { return };
        let first = self.pend_start;
        if self.packed_only && self.run.as_ref().map(|r| r.end != first).unwrap_or(false) {
            self.emit_run();
        }
        let atdf = self.atdf;
        let run = self.run.get_or_insert_with(|| RunInfo { start: first, first_at, atdf, ..RunInfo::default() });
        for r in self.pending.drain(..) {
            run.records += 1;
            run.last_at = r.at;
            if r.is("PRR") {
                let k = r.site_key();
                match run.prrs.iter_mut().find(|(s, _)| *s == k) {
                    Some((_, n)) => *n += 1,
                    None => run.prrs.push((k, 1)),
                }
            }
        }
        run.end = self.pending_end;
    }

    /// `exact`: the record's header and body are in the input just as they are written, so its bytes can be copied back.
    pub(crate) fn add(&mut self, rec: Rec, at: usize, end: usize, exact: bool) {
        if !self.fold || (self.packed_only && !rec.packed) || rec.repaired || !exact {
            self.flush_pending();
            self.emit_run();
            self.push_ind(rec);
            return;
        }
        // Records must follow one another in the input with nothing dropped or moved between them.
        if !self.pending.is_empty() && self.packed_only && at != self.pending_end {
            self.flush_pending();
        }
        let site = rec.site_key();
        let inner = matches!(rec.kind(), "DTR" | "GDR" | "BPS" | "EPS");
        let test = matches!(rec.kind(), "PTR" | "MPR" | "FTR");
        let mut taken = false;
        if rec.is("PIR") && !self.open.contains(&site) && (self.clean() || !self.open.is_empty()) {
            self.open.push(site);
            taken = true;
        } else if rec.is("PRR") && self.open.contains(&site) {
            self.open.retain(|s| *s != site);
            taken = true;
        } else if test && (self.open.contains(&site) || rec.is_default_only() && !self.open.is_empty()) {
            taken = true;
        } else if inner && !self.open.is_empty() {
            taken = true;
        } else if inner && self.clean() && self.run.as_ref().map(|r| !self.packed_only || r.end == at).unwrap_or(false) && self.pending.is_empty() {
            // Between parts: extends the stretch directly.
            let r = self.run.as_mut().unwrap();
            r.records += 1;
            r.last_at = rec.at;
            r.end = end;
            return;
        }
        if !taken {
            self.flush_pending();
            self.emit_run();
            self.push_ind(rec);
            return;
        }
        if self.pending.is_empty() {
            self.pend_start = at;
        }
        self.pending.push(rec);
        self.pending_end = end;
        if self.open.is_empty() {
            self.fold_pending();
        } else if self.pending.len() > PENDING_MAX {
            self.flush_pending();
        }
    }

    /// ATDF: what a stretch needs to be read again (the separator, and whether the data is scaled).
    pub(crate) fn set_atdf(&mut self, sep: char, scaled: bool) {
        self.atdf = Some((sep, scaled));
    }

    pub(crate) fn finish(mut self) -> Vec<Rec> {
        self.flush_pending();
        self.recs
    }
}

