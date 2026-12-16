//! Corrupt a valid file in many ways. The tool must never panic, must report what it changed, and must produce a
//! file that repairs to itself (a second pass changes nothing).

mod common;

use common::{valid_file, valid_records, E};
use stdf_tools::check::Options;
use stdf_tools::report::Severity;
use stdf_tools::{repair_bytes, Format};

fn opts() -> Options {
    Options { audit_time: Some(1_700_001_000), ..Options::default() }
}

fn repair(d: &[u8]) -> (Option<Vec<u8>>, stdf_tools::report::Report) {
    let o = repair_bytes("t", d, Some(Format::Stdf), &opts());
    (o.output().cloned(), o.report)
}

/// Repair, then repair the result: the second pass must change nothing.
fn assert_idempotent(label: &str, d: &[u8]) {
    let (out, rep) = repair(d);
    let Some(out) = out else { return };
    let (out2, rep2) = repair(&out);
    let changes: Vec<_> = rep2.issues.iter().filter(|i| i.action.changes_file()).collect();
    assert!(changes.is_empty(), "{label}: second pass changed things: {:?}\nfirst pass: {:#?}", changes, rep.issues);
    assert_eq!(out2.as_deref(), Some(&out[..]), "{label}: second pass altered the bytes");
}

#[test]
fn valid_files_are_clean_and_unchanged() {
    for e in [E::Le, E::Be] {
        let d = valid_file(e);
        let (out, rep) = repair(&d);
        assert!(rep.issues.is_empty(), "{:#?}", rep.issues);
        assert_eq!(rep.exit_code(), 0);
        assert_eq!(out.unwrap(), d, "a valid file must be written back byte for byte");
    }
}

#[test]
fn truncate_at_every_byte() {
    for e in [E::Le, E::Be] {
        let d = valid_file(e);
        for n in 0..d.len() {
            let cut = &d[..n];
            let (_, _) = repair(cut); // must not panic
            assert_idempotent(&format!("truncated to {n}"), cut);
        }
    }
}

#[test]
fn truncation_inside_the_last_data_record_is_reported() {
    let d = valid_file(E::Le);
    let (_, rep) = repair(&d[..d.len() - 3]);
    assert!(rep.issues.iter().any(|i| i.severity == Severity::Error), "{:#?}", rep.issues);
    assert_eq!(rep.exit_code(), 1);
}

#[test]
fn drop_each_record() {
    for e in [E::Le, E::Be] {
        let recs = valid_records(e);
        for k in 0..recs.len() {
            let d: Vec<u8> = recs.iter().enumerate().filter(|(i, _)| *i != k).flat_map(|(_, r)| r.clone()).collect();
            let (out, rep) = repair(&d);
            assert!(out.is_some(), "dropping record {k}");
            // WCR, the PTRs, TSR, HBR and SBR are optional: a file without one is valid and must be left alone.
            let optional = k == 2 || (4..20).contains(&k) && matches!((k - 4) % 4, 1 | 2) || (21..=23).contains(&k);
            if optional {
                assert!(rep.issues.is_empty(), "dropping optional record {k}: {:#?}", rep.issues);
                assert_eq!(out.unwrap(), d);
            } else {
                assert!(rep.issues.iter().any(|i| i.action.changes_file()), "dropping record {k} was not noticed");
            }
            assert_idempotent(&format!("drop record {k}"), &d);
        }
    }
}

#[test]
fn damaged_record_lengths() {
    let e = E::Le;
    let recs = valid_records(e);
    for k in 0..recs.len() {
        for delta in [-3i32, -1, 1, 5, 1000] {
            let mut r = recs.clone();
            let len = u16::from_le_bytes([r[k][0], r[k][1]]) as i32;
            let nl = (len + delta).clamp(0, 65535) as u16;
            if nl as i32 == len {
                continue;
            }
            r[k][0..2].copy_from_slice(&nl.to_le_bytes());
            let d = r.concat();
            repair(&d); // must not panic
            assert_idempotent(&format!("record {k} REC_LEN {delta:+}"), &d);
        }
    }
}

#[test]
fn garbage_between_records() {
    let recs = valid_records(E::Le);
    for k in 1..recs.len() {
        let mut d = Vec::new();
        for (i, r) in recs.iter().enumerate() {
            if i == k {
                d.extend_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF, 0x01, 0x02, 0x03]);
            }
            d.extend_from_slice(r);
        }
        let (out, rep) = repair(&d);
        assert!(out.is_some());
        assert!(rep.issues.iter().any(|i| i.action.changes_file()), "garbage before record {k} not reported");
        assert_idempotent(&format!("garbage before {k}"), &d);
    }
}

#[test]
fn every_byte_flipped_never_panics() {
    let d = valid_file(E::Le);
    let mut x = 0x9E37_79B9u32;
    for i in 0..d.len() {
        let mut c = d.clone();
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        c[i] ^= (x & 0xFF) as u8 | 1;
        repair(&c);
        assert_idempotent(&format!("byte {i} flipped"), &c);
    }
}

#[test]
fn missing_far_and_mir_are_synthesised() {
    let recs = valid_records(E::Le);
    let no_far: Vec<u8> = recs[1..].concat();
    let (out, rep) = repair(&no_far);
    assert!(rep.issues.iter().any(|i| i.rec == "FAR" && i.action == stdf_tools::report::Action::Synthesised));
    let out = out.unwrap();
    assert_eq!(&out[2..5], &[0, 10, 2], "FAR first, CPU_TYPE 2 for little-endian");
    let no_mir: Vec<u8> = recs.iter().enumerate().filter(|(i, _)| *i != 1).flat_map(|(_, r)| r.clone()).collect();
    let (_, rep) = repair(&no_mir);
    assert!(rep.issues.iter().any(|i| i.rec == "MIR" && i.action == stdf_tools::report::Action::Synthesised));
}

#[test]
fn not_stdf_at_all_is_unrecoverable() {
    let (out, rep) = repair(b"hello world, this is not an stdf file at all");
    assert!(out.is_none());
    assert_eq!(rep.exit_code(), 2);
}

#[test]
fn unclosed_part_can_be_dropped_instead_of_closed() {
    use stdf_tools::{repair_bytes, Format};
    let recs = common::valid_records(common::E::Le);
    // Remove the first PRR (the 6th record: FAR MIR WCR WIR PIR PTR PTR PRR).
    let prr = recs.iter().position(|r| r[2] == 5 && r[3] == 20).unwrap();
    let data: Vec<u8> = recs.iter().enumerate().filter(|(i, _)| *i != prr).flat_map(|(_, r)| r.clone()).collect();
    let keep = repair_bytes("t", &data, Some(Format::Stdf), &Options::default());
    assert!(keep.report.issues.iter().any(|i| i.rec == "PRR" && i.action == stdf_tools::report::Action::Synthesised));
    let drop = repair_bytes("t", &data, Some(Format::Stdf), &Options { drop_unclosed_parts: true, ..Options::default() });
    assert!(drop.report.issues.iter().any(|i| i.rec == "PIR" && i.action == stdf_tools::report::Action::Dropped));
    assert!(drop.report.issues.iter().any(|i| i.rec == "WRR" && i.field.as_deref() == Some("PART_CNT") && i.action == stdf_tools::report::Action::Corrected));
    assert!(drop.report.issues.iter().any(|i| i.rec == "PCR" && i.field.as_deref() == Some("PART_CNT") && i.action == stdf_tools::report::Action::Corrected));
    let out = drop.output().unwrap().clone();
    assert!(out.len() < keep.output().unwrap().len());
    assert_idempotent("dropped part", &out);
}

#[test]
fn files_joined_end_to_end_are_split() {
    use stdf_tools::{repair_bytes, Format};
    for e in [common::E::Le, common::E::Be] {
        let one = common::valid_file(e);
        let two: Vec<u8> = [one.clone(), one.clone()].concat();
        let o = repair_bytes("t", &two, Some(Format::Stdf), &Options::default());
        assert_eq!(o.pieces.len(), 2);
        assert!(o.pieces.iter().all(|p| *p == one), "each piece is the original file");
        assert_eq!(o.report.exit_code(), 0, "{:?}", o.report.issues.iter().filter(|i| i.action.changes_file()).collect::<Vec<_>>());
        // The second file has lost its FAR: it still starts a new file at its MIR.
        let far_len = common::valid_records(e)[0].len();
        let no_far: Vec<u8> = [one.clone(), one[far_len..].to_vec()].concat();
        let o = repair_bytes("t", &no_far, Some(Format::Stdf), &Options::default());
        assert_eq!(o.pieces.len(), 2);
        // Three files, the middle one cut short.
        let cut = one[..one.len() - 30].to_vec();
        let three: Vec<u8> = [one.clone(), cut, one.clone()].concat();
        let o = repair_bytes("t", &three, Some(Format::Stdf), &Options::default());
        assert!(o.pieces.len() >= 2, "{} pieces", o.pieces.len());
        for p in &o.pieces {
            assert_idempotent("split piece", p);
        }
    }
}

/// Leaving clean parts in the input instead of holding their records must change nothing but memory use.
#[test]
fn folding_runs_gives_the_same_result() {
    use stdf_tools::{repair_bytes, Format};
    fn same(label: &str, d: &[u8]) {
        let on = repair_bytes("t", d, Some(Format::Stdf), &Options { audit_time: Some(1), ..Options::default() });
        let off = repair_bytes("t", d, Some(Format::Stdf), &Options { audit_time: Some(1), fold_runs: false, ..Options::default() });
        assert_eq!(on.pieces, off.pieces, "{label}: output differs");
        let key = |o: &stdf_tools::Outcome| {
            let mut v: Vec<String> = o.report.issues.iter().map(|i| format!("{:?}|{}|{:?}|{}|{:?}", i.severity, i.rec, i.field, i.problem, i.action)).collect();
            v.sort();
            v
        };
        assert_eq!(key(&on), key(&off), "{label}: report differs");
        assert_eq!(on.report.records_read, off.report.records_read, "{label}: records read");
        assert_eq!(on.report.records_written, off.report.records_written, "{label}: records written");
    }
    for e in [common::E::Le, common::E::Be] {
        let recs = common::valid_records(e);
        let all: Vec<u8> = recs.concat();
        same("valid", &all);
        for n in 0..all.len() {
            same(&format!("cut at {n}"), &all[..n]);
        }
        for k in 0..recs.len() {
            let d: Vec<u8> = recs.iter().enumerate().filter(|(i, _)| *i != k).flat_map(|(_, r)| r.clone()).collect();
            same(&format!("without record {k}"), &d);
        }
        for k in 0..recs.len() {
            // Each record twice, and each record moved to the end.
            let mut dup = recs.clone();
            dup.insert(k, recs[k].clone());
            same(&format!("record {k} twice"), &dup.concat());
            let mut mv = recs.clone();
            let r = mv.remove(k);
            mv.push(r);
            same(&format!("record {k} last"), &mv.concat());
        }
        for i in (0..all.len()).step_by(3) {
            let mut c = all.clone();
            c[i] ^= 0x5a;
            same(&format!("byte {i} flipped"), &c);
        }
        let two = [all.clone(), all.clone()].concat();
        same("two files", &two);
    }
}

/// HEAD_NUM 255 is the summary for all test sites, whatever SITE_NUM holds (STDF V4 p.22), so its PART_CNT is
/// compared with every PRR in the file.
#[test]
fn a_summary_pcr_counts_every_site() {
    for e in [E::Le, E::Be] {
        let mut v = valid_records(e);
        let pcr = v.iter_mut().find(|r| r[2] == 1 && r[3] == 30).expect("the fixture has a PCR");
        assert_eq!(pcr[4], 255, "the fixture's PCR is a summary");
        pcr[5] = 0; // SITE_NUM
        let (_, rep) = repair(&v.concat());
        assert!(rep.issues.iter().all(|i| i.field.as_deref() != Some("PART_CNT")), "{:?}", rep.issues);
        // A count that is wrong is still reported.
        let pcr = v.iter_mut().find(|r| r[2] == 1 && r[3] == 30).unwrap();
        let off = if e == E::Le { 6 } else { 6 };
        pcr[off..off + 4].copy_from_slice(&match e { E::Le => 99u32.to_le_bytes(), E::Be => 99u32.to_be_bytes() });
        let (_, rep) = repair(&v.concat());
        assert!(rep.issues.iter().any(|i| i.field.as_deref() == Some("PART_CNT")), "{:?}", rep.issues);
    }
}

/// A parallel-test lot writes every site's tests between the PIRs and the PRRs, so one touchdown can hold
/// more records than any small fixed limit. Such a lot must still be left in the input, not held record by record.
#[test]
fn a_wide_parallel_touchdown_is_still_folded() {
    use stdf_tools::{repair_bytes, Format};
    let recs = common::valid_records(common::E::Le);
    let find = |t: u8, s: u8| recs.iter().find(|r| r[2] == t && r[3] == s).expect("template record").clone();
    let (pir, ptr, prr) = (find(5, 10), find(15, 10), find(5, 20));
    let first_pir = recs.iter().position(|r| r[2] == 5 && r[3] == 10).unwrap();
    let last_prr = recs.iter().rposition(|r| r[2] == 5 && r[3] == 20).unwrap();
    let with_site = |t: &[u8], head_at: usize, site: u8| {
        let mut v = t.to_vec();
        v[head_at + 1] = site;
        v
    };
    let mut d: Vec<u8> = recs[..first_pir].concat();
    for _touchdown in 0..2 {
        for site in 1..=4u8 {
            d.extend(with_site(&pir, 4, site));
        }
        // 4 sites x 13,000 tests: 52,000 test records between the PIRs and the PRRs.
        for test in 0..13_000u32 {
            for site in 1..=4u8 {
                let mut p = with_site(&ptr, 8, site);
                p[4..8].copy_from_slice(&(1000 + test).to_le_bytes());
                d.extend(p);
            }
        }
        for site in 1..=4u8 {
            d.extend(with_site(&prr, 4, site));
        }
    }
    d.extend(recs[last_prr + 1..].concat());
    let opts = Options { audit_time: Some(1), ..Options::default() };
    let on = repair_bytes("t", &d, Some(Format::Stdf), &opts);
    let off = repair_bytes("t", &d, Some(Format::Stdf), &Options { audit_time: Some(1), fold_runs: false, ..Options::default() });
    assert_eq!(on.pieces, off.pieces, "folding changed the output");
    let held: usize = on.groups.iter().map(|g| g.len()).sum();
    assert!(held < 1000, "{held} records held: the touchdown was not folded");
}

/// A custom record (REC_TYP 200 and up) with eight bytes of data.
fn custom(e: E) -> Vec<u8> {
    common::rec(e, 200, 1, &[0, 1, 2, 3, 4, 5, 6, 7])
}

/// Repair with folding on and off; both must give the same file.
fn both_ways(label: &str, d: &[u8]) -> stdf_tools::Outcome {
    let on = repair_bytes("t", d, Some(Format::Stdf), &opts());
    let off = repair_bytes("t", d, Some(Format::Stdf), &Options { fold_runs: false, ..opts() });
    assert_eq!(on.pieces, off.pieces, "{label}: folding changed the output");
    on
}

/// Custom records in a row, any number of them, are records like any other: a valid file that holds them is clean and
/// written back as it is.
#[test]
fn runs_of_custom_records_are_kept() {
    for e in [E::Le, E::Be] {
        for k in [1, 2, 3, 10] {
            let mut d = Vec::new();
            for r in valid_records(e) {
                let prr = r[2] == 5 && r[3] == 20;
                d.extend(r);
                if prr {
                    for _ in 0..k {
                        d.extend(custom(e));
                    }
                }
            }
            let out = both_ways(&format!("{k} in a row"), &d);
            let errors: Vec<_> = out.report.issues.iter().filter(|i| i.severity != Severity::Info).collect();
            assert!(errors.is_empty(), "{k} in a row: {errors:#?}");
            assert_eq!(out.pieces[0], d, "{k} in a row: the file must be written back as it is");
        }
    }
}

/// Bytes that are not a record, in a file with a custom record between every two records: the bytes are reported once,
/// and every part is kept.
#[test]
fn junk_before_custom_records_loses_no_part() {
    for e in [E::Le, E::Be] {
        let recs = valid_records(e);
        let parts = recs.iter().filter(|r| r[2] == 5 && r[3] == 20).count();
        let mut d = Vec::new();
        for (i, r) in recs.into_iter().enumerate() {
            d.extend(r);
            if i == 1 {
                d.extend([0x5a; 7]);
            }
            d.extend(custom(e));
        }
        let out = both_ways("junk", &d);
        let junk: Vec<_> = out.report.issues.iter().filter(|i| i.problem.contains("not a record")).collect();
        assert_eq!(junk.len(), 1, "{:#?}", out.report.issues);
        let prrs = stdf_tools::repair_bytes("t", &out.pieces[0], Some(Format::Stdf), &Options { to: Some(Format::Atdf), ..opts() });
        let text = String::from_utf8(prrs.pieces[0].clone()).unwrap();
        assert_eq!(text.lines().filter(|l| l.starts_with("PRR:")).count(), parts);
        assert_idempotent("junk", &d);
    }
}

/// A test result between two parts belongs to neither. It is reported and left where it is.
#[test]
fn results_between_two_parts_are_reported() {
    for e in [E::Le, E::Be] {
        let recs = valid_records(e);
        let ptr = recs.iter().find(|r| r[2] == 15 && r[3] == 10).unwrap().clone();
        let first_prr = recs.iter().position(|r| r[2] == 5 && r[3] == 20).unwrap();
        let mut v = recs.clone();
        v.insert(first_prr + 1, ptr);
        let d = v.concat();
        let out = both_ways("between", &d);
        let said: Vec<_> = out.report.issues.iter().filter(|i| i.problem.contains("between two parts")).collect();
        assert_eq!(said.len(), 1, "{:#?}", out.report.issues);
        assert_eq!(said[0].action, stdf_tools::report::Action::Kept);
        assert_eq!(out.pieces[0], d, "the record is left where it is");
        assert_idempotent("between", &d);
    }
}
