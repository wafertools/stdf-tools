//! Summary records a file usually holds but the spec does not require (HBR, SBR, TSR): Inspect lists what is missing,
//! a plain repair leaves the file as it is, and `add_summaries` adds them, counted from the file's own records.

mod common;

use common::{valid_records, E};
use stdf_tools::check::Options;
use stdf_tools::record::Val;
use stdf_tools::repair_bytes;
use stdf_tools::summary::summarise_bytes;

/// The common valid file without its HBR, SBR and TSR, and with its first part failed (so hard bin 1 holds a failed part
/// and three passed ones).
fn without_summaries(e: E) -> Vec<u8> {
    let mut recs = valid_records(e);
    recs.retain(|r| !matches!((r[2], r[3]), (1, 40) | (1, 50) | (10, 30)));
    let first_prr = recs.iter().position(|r| (r[2], r[3]) == (5, 20)).unwrap();
    recs[first_prr][4 + 2] = 0x08; // PART_FLG bit 3: the part failed
    recs.concat()
}

fn missing(data: &[u8]) -> Vec<(String, bool)> {
    summarise_bytes("t.stdf", data, None, None).files[0].usual_missing.iter().map(|u| (u.record.clone(), u.can_add)).collect()
}

#[test]
fn inspect_lists_the_usual_records_that_are_missing() {
    let data = without_summaries(E::Le);
    let s = summarise_bytes("t.stdf", &data, None, None);
    assert_eq!(s.exit_code, 0, "a file without HBR, SBR and TSR is valid");
    let m = missing(&data);
    for r in ["HBR", "SBR", "TSR"] {
        assert!(m.contains(&(r.to_string(), true)), "{r} listed as one that can be added: {m:?}");
    }
    assert!(m.contains(&("SDR".to_string(), false)), "SDR listed, and not one that can be added: {m:?}");
    assert!(!m.iter().any(|(r, _)| r == "WCR"), "the file has a WCR: {m:?}");
    let text = s.to_text();
    assert!(text.contains("stdf-tools repair --add-summaries adds the HBR, SBR and TSR"), "{text}");
    assert!(s.to_json().contains("\"usual_missing\":[{\"record\":\"HBR\""));
}

#[test]
fn a_plain_repair_does_not_add_them() {
    let data = without_summaries(E::Le);
    let out = repair_bytes("t.stdf", &data, None, &Options { audit_time: Some(1), ..Options::default() });
    assert_eq!(out.report.exit_code(), 0);
    assert_eq!(out.output().unwrap(), &data, "a valid file is written back unchanged");
}

#[test]
fn add_summaries_counts_them_from_the_parts_and_results() {
    for e in [E::Le, E::Be] {
        let data = without_summaries(e);
        let opts = Options { audit_time: Some(1), add_summaries: true, ..Options::default() };
        let out = repair_bytes("t.stdf", &data, None, &opts);
        assert_eq!(out.report.exit_code(), 0, "adding what was asked for is not a defect");
        assert_eq!(out.report.records_synthesised, 1 + 1 + 2 + 1, "one HBR, one SBR, two TSRs and the ATR");
        let recs = &out.groups[0];
        let hbr: Vec<_> = recs.iter().filter(|r| r.is("HBR")).collect();
        assert_eq!(hbr.len(), 1);
        assert_eq!((hbr[0].u("HEAD_NUM"), hbr[0].u("HBIN_NUM"), hbr[0].u("HBIN_CNT")), (Some(255), Some(1), Some(4)));
        assert_eq!(hbr[0].c("HBIN_PF"), Some(&b" "[..]), "a bin with passed and failed parts has no pass/fail flag");
        let tsr: Vec<_> = recs.iter().filter(|r| r.is("TSR")).collect();
        assert_eq!(tsr.iter().map(|r| r.u("TEST_NUM").unwrap()).collect::<Vec<_>>(), vec![100, 101]);
        let t = tsr[0];
        assert_eq!((t.u("EXEC_CNT"), t.u("FAIL_CNT"), t.u("ALRM_CNT")), (Some(4), Some(0), Some(0)));
        let r = |f: &str| match t.get(f) {
            Some(Val::R(v)) => *v,
            _ => panic!("{f}"),
        };
        assert_eq!((r("TEST_MIN"), r("TEST_MAX"), r("TST_SUMS"), r("TST_SQRS")), (1.5, 4.5, 12.0, 41.0));
        assert_eq!(t.get("OPT_FLAG"), Some(&Val::B(vec![0xCC])), "only TEST_TIM is marked not stated");
        // They sit before the MRR, and the file now has nothing of them missing.
        assert!(recs.last().unwrap().is("MRR"));
        let again = missing(out.output().unwrap());
        assert!(!again.iter().any(|(r, _)| matches!(r.as_str(), "HBR" | "SBR" | "TSR")), "{again:?}");
    }
}

#[test]
fn records_the_file_already_has_are_left_alone() {
    let data = common::valid_file(E::Le);
    let opts = Options { audit_time: Some(1), add_summaries: true, ..Options::default() };
    let out = repair_bytes("t.stdf", &data, None, &opts);
    assert_eq!(out.report.records_synthesised, 0);
    assert_eq!(out.output().unwrap(), &data);
}
