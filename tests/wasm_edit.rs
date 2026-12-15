//! The browser layer: marks and issue links survive a series of edits. Run with `--features wasm`.
#![cfg(feature = "wasm")]

mod common;
use stdf_repair::wasm::{repair, Repaired};

fn recs(r: &Repaired, edit: bool) -> serde_like::Json {
    serde_like::Json(r.records_json(0, 0, 1000, edit))
}

/// A tiny way to look into the JSON text without a JSON crate.
mod serde_like {
    pub struct Json(pub String);
    impl Json {
        /// How many times the text occurs.
        pub fn count(&self, s: &str) -> usize {
            self.0.matches(s).count()
        }
    }
}

fn start() -> Repaired {
    // The fixture with a NaN result in its first PTR: the repair writes a default there and marks it.
    let mut v = common::valid_records(common::E::Le);
    let ptr = v.iter_mut().find(|r| r[2] == 15 && r[3] == 10).unwrap();
    ptr[4 + 8..4 + 12].copy_from_slice(&[0, 0, 0xC0, 0x7F]);
    repair("t.stdf", &v.concat(), "auto", "keep", true, false, false, false, 0)
}

fn ptr_index(r: &Repaired) -> Vec<usize> {
    let j = r.records_json(0, 0, 1000, false);
    j.split("{\"i\":").skip(1).filter(|c| c.contains("\"name\":\"PTR\"")).map(|c| c.split(',').next().unwrap().parse().unwrap()).collect()
}

#[test]
fn every_edit_keeps_its_mark_and_the_tools_marks_stay() {
    let mut r = start();
    let orange = recs(&r, false).count("defaulted");
    assert!(orange > 0, "the repair should have marked a record it wrote");
    let ptrs = ptr_index(&r);
    let (opts, now) = ((true, false, false, false), 0);
    let apply = |r: &mut Repaired, line: String| r.apply_edits(0, &line, opts.0, opts.1, opts.2, opts.3, now).unwrap();
    apply(&mut r, format!("{}\tset\tRESULT\t2.5", ptrs[1]));
    apply(&mut r, format!("{}\tset\tRESULT\t3.5", ptrs[2]));
    apply(&mut r, format!("{}\tset\tTEST_TXT\tsecond", ptrs[2]));
    let j = recs(&r, false);
    assert_eq!(j.count("edited by you"), 3);
    assert_eq!(j.count("defaulted"), orange, "the tool's own marks must stay");
    // Deleting a record moves the later ones; the marks follow.
    apply(&mut r, format!("{}\tdelete\t\t", ptrs[0] - 1));
    let j = recs(&r, false);
    assert!(j.count("edited by you") >= 2);
    r.revert();
    assert_eq!(recs(&r, false).count("edited by you"), 0);
    assert_eq!(recs(&r, false).count("defaulted"), orange);
}

#[test]
fn issues_link_to_their_records_and_the_links_survive_edits() {
    let mut r = start();
    let linked = |r: &Repaired| r.report_json().matches("\"index\":").count();
    let before = linked(&r);
    let ptrs = ptr_index(&r);
    r.apply_edits(0, &format!("{}\tset\tRESULT\t9", ptrs[0]), true, false, false, false, 0).unwrap();
    let after = linked(&r);
    // The edit adds one issue with a link; every earlier link is kept.
    assert!(after > before, "{before} -> {after}");
    r.revert();
    assert_eq!(linked(&r), before);
}
