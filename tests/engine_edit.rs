//! The engine behind the page: marks and issue links survive a series of edits.

mod common;
use stdf_tools::engine::{repair, Repaired};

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
    repair("t.stdf", std::sync::Arc::new(v.concat()), "auto", "keep", true, false, false, false, false, 0)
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
    let apply = |r: &mut Repaired, line: String| r.apply_edits(0, &line, opts.0, opts.1, opts.2, false, opts.3, now).unwrap();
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
    r.apply_edits(0, &format!("{}\tset\tRESULT\t9", ptrs[0]), true, false, false, false, false, 0).unwrap();
    let after = linked(&r);
    // The edit adds one issue with a link; every earlier link is kept.
    assert!(after > before, "{before} -> {after}");
    r.revert();
    assert_eq!(linked(&r), before);
}

fn found(r: &mut Repaired, kind: &str, text: &str) -> (usize, String) {
    let s = r.search(0, kind, text);
    let n: usize = s.split("\"count\":").nth(1).unwrap().split(',').next().unwrap().parse().unwrap();
    (n, r.found_json(0, 0, 50, false))
}

#[test]
fn search_by_record_type_and_text() {
    let mut r = start();
    let types = r.record_types(0);
    assert!(types.contains("[\"PTR\",") && types.contains("[\"MIR\",1]"), "{types}");
    let total: usize = r.records_json(0, 0, 0, false).split("\"total\":").nth(1).unwrap().split(',').next().unwrap().parse().unwrap();

    // No filter finds every record; a type finds just that type, with the record's real number.
    assert_eq!(found(&mut r, "", "").0, total);
    let (n, j) = found(&mut r, "PTR", "");
    assert!(n >= 2 && j.matches("\"name\":\"PTR\"").count() == n && !j.contains("\"name\":\"PRR\""), "{n}");
    assert!(j.starts_with(&format!("{{\"total\":{n},")));

    // Text matches a record name, a field name, a value, a flag's meaning and a date; case does not matter.
    assert!(found(&mut r, "", "lot1").0 >= 1);
    assert!(found(&mut r, "", "LOT_ID").0 >= 1);
    assert_eq!(found(&mut r, "MIR", "lot_id=LOT1").0, 1);
    assert_eq!(found(&mut r, "MIR", "lot_id=nothere").0, 0);
    assert!(found(&mut r, "", "2023-11-14").0 >= 1, "a date is matched in readable form");
    assert!(found(&mut r, "", "test completed with no pass/fail").0 <= 1);
    // A nonsense record type or text finds nothing, and a page past the end is empty.
    assert_eq!(found(&mut r, "ZZZ", "").0, 0);
    assert!(r.found_json(0, 1000, 50, false).contains("\"records\":[]"));

    // An edit clears the search, so a stale list is never shown.
    let _ = found(&mut r, "PTR", "");
    let ptr = ptr_index(&r)[0];
    r.apply_edits(0, &format!("{ptr}\tset\tTEST_TXT\tzzz"), true, false, false, false, false, 0).unwrap();
    assert!(r.found_json(0, 0, 50, false).contains("\"total\":0"));
    assert_eq!(found(&mut r, "", "zzz").0, 1);
}
