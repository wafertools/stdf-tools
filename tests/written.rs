//! What the tool writes: a repaired record reads back clean, text keeps its characters in every output, and several
//! inputs never write over each other's files.

mod common;

use common::{body, rec, valid_records, E};
use stdf_tools::check::Options;
use stdf_tools::repair_bytes;

/// An MPR whose RTN_INDX is left out, although RTN_STAT shares its count, is repaired into a record that reads back
/// clean, with the states kept.
#[test]
fn arrays_that_share_a_count_are_repaired_together() {
    let e = E::Le;
    let mut v = valid_records(e);
    let at = v.iter().position(|r| r[2] == 5 && r[3] == 20).unwrap();
    v.insert(at, rec(e, 15, 15, &body(e, |w| {
        w.u4(200);
        w.u1(1);
        w.u1(1);
        w.u1(0);
        w.u1(0);
        w.u2(2);
        w.u2(2);
        w.u1(0x21);
        w.r4(1.0);
        w.r4(2.0);
    })));
    let opts = Options { audit_time: None, ..Options::default() };
    let first = repair_bytes("t.stdf", &v.concat(), None, &opts);
    assert!(first.report.issues.iter().any(|i| i.rec == "MPR" && i.problem.contains("RTN_INDX is absent")), "{:?}", first.report.issues);
    let again = repair_bytes("t.stdf", &first.pieces[0], None, &opts);
    assert!(again.report.issues.iter().all(|i| !i.action.changes_file()), "{:?}", again.report.issues);
    let atdf = repair_bytes("t.stdf", &first.pieces[0], None, &Options { to: Some(stdf_tools::Format::Atdf), ..opts });
    let text = String::from_utf8(atdf.pieces[0].clone()).unwrap();
    let mpr: Vec<&str> = text.lines().find(|l| l.starts_with("MPR:")).unwrap().split('|').collect();
    assert_eq!((mpr[3], mpr[4]), ("1,2", "1,2"), "{mpr:?}");
}

/// STDF text is one byte a character. "µA" (0xB5 'A') stays "µA" in the tables, as it is on the page.
#[test]
fn units_keep_their_characters_in_the_tables() {
    let e = E::Le;
    let mut v = valid_records(e);
    let i = v.iter().position(|r| r[2] == 15 && r[3] == 10).unwrap();
    v[i] = rec(e, 15, 10, &body(e, |w| {
        w.u4(100);
        w.u1(1);
        w.u1(1);
        w.u1(0);
        w.u1(0);
        w.r4(1.5);
        w.cn("t");
        w.cn("");
        w.u1(0x02);
        w.out.extend_from_slice(&[0, 0, 0]);
        w.r4(0.0);
        w.r4(3.0);
        w.u1(2);
        w.out.extend_from_slice(&[0xB5, b'A']);
    }));
    let r = stdf_tools::engine::repair("t.stdf", std::sync::Arc::new(v.concat()), "auto", "keep", true, false, false, false, false, 0);
    let t = r.export_csv("results", usize::MAX).unwrap();
    let csv = String::from_utf8(t.bytes(0)).unwrap();
    assert!(csv.contains(",µA,"), "{csv}");
}

fn scratch(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("stdf-tools-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Two inputs with one name, from two folders, give two outputs and two reports, in a report folder that did not
/// exist; a converted file takes the extension of its new format.
#[test]
fn inputs_with_one_name_keep_their_own_outputs() {
    let d = scratch("names");
    for sub in ["a", "b"] {
        std::fs::create_dir_all(d.join(sub)).unwrap();
        std::fs::write(d.join(sub).join("x.stdf"), common::valid_file(E::Le)).unwrap();
    }
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_stdf-tools"))
        .args([d.join("a/x.stdf"), d.join("b/x.stdf")].iter().map(|p| p.as_os_str()))
        .args(["-o".as_ref(), d.join("out").as_os_str(), "--to".as_ref(), "atdf".as_ref(), "--report".as_ref(), d.join("reports").as_os_str()])
        .output()
        .unwrap();
    assert!(out.status.code().unwrap() < 2, "{}", String::from_utf8_lossy(&out.stderr));
    let names = |dir: &str| -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(d.join(dir)).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    };
    assert_eq!(names("out"), ["x.atdf", "x_2.atdf"]);
    assert_eq!(names("reports"), ["x.atdf.report.txt", "x_2.atdf.report.txt"]);
    std::fs::remove_dir_all(d).unwrap();
}
