//! The read-only summary: it agrees with the repair on every example, measures from the input, and flags a stated count
//! that differs from the parts in the file.

use std::path::PathBuf;
use stdf_tools::check::Options;
use stdf_tools::{decompress, repair_bytes, summary::summarise_bytes};

fn inputs() -> Vec<PathBuf> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/input");
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    v.sort();
    v
}

#[test]
fn agrees_with_the_repair_on_every_example() {
    for p in inputs() {
        let data = decompress(std::fs::read(&p).unwrap()).unwrap();
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        let rep = repair_bytes(&name, &data, None, &Options::default()).report;
        let s = summarise_bytes(&name, &data, None, None);
        assert_eq!(s.exit_code, rep.exit_code(), "{name}: exit code");
        assert_eq!(s.fatal, rep.fatal, "{name}: fatal");
        if s.fatal.is_none() {
            let records: u64 = s.files.iter().map(|f| f.records).sum();
            assert_eq!(records, rep.records_read, "{name}: records read");
        }
    }
}

#[test]
fn a_clean_file_is_clean_and_counts_its_parts() {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/input/valid.stdf");
    let data = std::fs::read(p).unwrap();
    let s = summarise_bytes("valid.stdf", &data, None, None);
    assert_eq!(s.exit_code, 0);
    assert_eq!(s.files.len(), 1);
    let f = &s.files[0];
    assert_eq!((f.parts, f.passed, f.failed), (2, 2, 0));
    assert_eq!(f.stated_parts, Some(2));
    assert!(!f.parts_differ() && !f.good_differs());
    assert_eq!(f.wafers.len(), 1);
    assert_eq!((f.wafers[0].parts, f.wafers[0].stated_parts), (2, Some(2)));
}

#[test]
fn a_stated_count_that_differs_is_flagged() {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/input/valid.stdf");
    let mut data = std::fs::read(p).unwrap();
    // PCR is record type 1, subtype 30: a four-byte header, then HEAD_NUM, SITE_NUM, PART_CNT (U4, little-endian).
    let at = (0..data.len() - 4).find(|&i| data[i + 2] == 1 && data[i + 3] == 30).expect("a PCR");
    data[at + 4 + 2] = 9;
    let s = summarise_bytes("patched.stdf", &data, None, None);
    let f = &s.files[0];
    assert_eq!(f.stated_parts, Some(9));
    assert_eq!(f.parts, 2, "parts are measured from the PRRs, not taken from the PCR");
    assert!(f.parts_differ());
}

#[test]
fn several_files_joined_give_several_summaries() {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/input/two_files_in_one.stdf");
    let s = summarise_bytes("two.stdf", &std::fs::read(p).unwrap(), None, None);
    assert!(s.files.len() >= 2);
}

#[test]
fn json_is_balanced_and_names_its_keys() {
    for p in inputs() {
        let data = decompress(std::fs::read(&p).unwrap()).unwrap();
        let j = summarise_bytes("x", &data, None, None).to_json();
        let (mut depth, mut in_str, mut esc) = (0i32, false, false);
        for c in j.chars() {
            if in_str {
                match (esc, c) {
                    (true, _) => esc = false,
                    (false, '\\') => esc = true,
                    (false, '"') => in_str = false,
                    _ => {}
                }
            } else {
                match c {
                    '"' => in_str = true,
                    '{' | '[' => depth += 1,
                    '}' | ']' => depth -= 1,
                    _ => {}
                }
            }
            assert!(depth >= 0, "{}", p.display());
        }
        assert_eq!(depth, 0, "{}", p.display());
        assert!(j.contains("\"exit_code\""));
    }
}

#[test]
fn a_value_that_cannot_be_repaired_is_said() {
    let run = |args: &[&str]| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_stdf-tools")).args(args).output().unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)
    };
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/input/bad_bin.stdf");
    let seen = run(&["inspect", file]);
    assert!(seen.contains("health: not fully repairable: 1 error(s), 0 warning(s), 1 of them cannot be repaired"), "{seen}");
    assert!(seen.contains("next: correct the value by hand"), "{seen}");
    let done = run(&["repair", file, "--dry-run", "-q"]);
    assert!(done.contains(": not fully repaired - ") && done.contains("; 1 could not be repaired"), "{done}");
    let fixed = run(&["repair", concat!(env!("CARGO_MANIFEST_DIR"), "/examples/input/drop_MRR.stdf"), "--dry-run", "-q"]);
    assert!(fixed.contains(": repaired - "), "{fixed}");
}

#[test]
fn the_audit_record_says_what_was_changed() {
    let line = |name: &str| {
        let data = std::fs::read(format!("{}/examples/input/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let opts = stdf_tools::check::Options { audit_time: Some(1), ..Default::default() };
        let out = stdf_tools::repair_bytes(name, &data, None, &opts);
        let atdf = stdf_tools::repair_bytes(name, &data, None, &stdf_tools::check::Options { to: Some(stdf_tools::Format::Atdf), ..opts });
        let text = String::from_utf8_lossy(&atdf.pieces[0]).into_owned();
        assert_eq!(out.report.exit_code(), 1);
        text.lines().find(|l| l.starts_with("ATR:")).expect("an ATR").to_string()
    };
    let mrr = line("drop_MRR.stdf");
    assert!(mrr.ends_with(": added MRR"), "{mrr}");
    let cut = line("trunc_in_PRR.stdf");
    assert!(cut.contains("added ") && cut.contains("; shortened PTR"), "{cut}");
    assert!(cut.len() < 280, "{cut}");
    // A change to a value alone is recorded too.
    let short = line("short_PIR.stdf");
    assert!(short.ends_with(": placeholder in PIR.SITE_NUM"), "{short}");
}
