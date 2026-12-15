//! ATDF repair tests. The fixture is written by hand from the ATDF spec's field order, not from the crate's tables.

use stdf_repair::check::Options;
use stdf_repair::{repair_bytes, Format, Outcome};

const VALID: &str = "FAR:A|4|2|S
MIR:LOT1|CHIP|prog|node|TST|8:00:00 1-JAN-2020|8:05:00 1-JAN-2020|op|P|1
SDR:1|1|1,2
WIR:1|8:05:00 1-JAN-2020|1|W01
PIR:1|1
PTR:1001|1|1|1.5|P||leak|||nA|0|5
PRR:1|1|1|1|P|1|1|3|4
PIR:1|2
PTR:1001|1|2|9.5|F||leak||H|nA|0|5
PRR:1|2|2|1|F|2|2|4|4
WRR:1|8:09:00 1-JAN-2020|2|W01|1
PCR:||2|0|0|1
HBR:||1|1|P
HBR:||2|1|F
SBR:||1|1|P
SBR:||2|1|F
MRR:8:10:00 1-JAN-2020|
";

fn run(data: &[u8], to: Option<Format>) -> Outcome {
    let opts = Options { audit_time: Some(1_600_000_000), to, ..Options::default() };
    repair_bytes("t.atdf", data, Some(Format::Atdf), &opts)
}

#[test]
fn valid_atdf_is_clean() {
    let o = run(VALID.as_bytes(), None);
    let changed: Vec<_> = o.report.issues.iter().filter(|i| i.action.changes_file()).collect();
    assert!(changed.is_empty(), "{changed:?}");
    assert_eq!(o.report.exit_code(), 0);
}

#[test]
fn converts_to_stdf_and_back() {
    let o = run(VALID.as_bytes(), Some(Format::Stdf));
    let stdf = o.output.unwrap();
    let back = repair_bytes("t.stdf", &stdf, Some(Format::Stdf), &Options { to: Some(Format::Atdf), audit_time: None, ..Options::default() });
    assert_eq!(back.report.exit_code(), 0, "{:?}", back.report.issues);
    let text = String::from_utf8(back.output.unwrap()).unwrap();
    for line in ["FAR:A|4|2|S", "PRR:1|1|1|1|P|1|1|3|4", "PTR:1001|1|2|9.5|F||leak||H|nA|0|5", "MRR:8:10:00 1-JAN-2020"] {
        assert!(text.lines().any(|l| l == line), "missing {line}\n{text}");
    }
}

#[test]
fn truncate_at_every_byte() {
    for n in 0..VALID.len() {
        let o = run(&VALID.as_bytes()[..n], None);
        if let Some(out) = &o.output {
            let again = run(out, None);
            let changed: Vec<_> = again.report.issues.iter().filter(|i| i.action.changes_file() && i.problem != "audit trail record added").collect();
            assert!(changed.is_empty(), "cut at {n}: second pass changed {changed:?}");
        }
    }
}

#[test]
fn damaged_values_are_reported() {
    for (from, to) in [("8:00:00 1-JAN-2020", "8:00:00 1-FOO-2020"), ("|1|1|1.5|", "|1|1|abc|"), ("PRR:1|1|1|1|P", "PRR:1|1|1|1|Q"), ("A|4|2|S", "A|4|2|Z")] {
        let bad = VALID.replacen(from, to, 1);
        let o = run(bad.as_bytes(), None);
        assert!(o.report.issues.iter().any(|i| i.severity != stdf_repair::report::Severity::Info && i.action.changes_file()), "{from} -> {to} went unnoticed");
        assert!(o.output.is_some());
    }
}

#[test]
fn missing_lines_are_synthesised() {
    for (i, _) in VALID.lines().enumerate() {
        let bad: String = VALID.lines().enumerate().filter(|(k, _)| *k != i).map(|(_, l)| format!("{l}\n")).collect();
        let o = run(bad.as_bytes(), None);
        let out = o.output.unwrap_or_default();
        let again = run(&out, None);
        assert!(again.report.issues.iter().all(|x| !x.action.changes_file() || x.problem == "audit trail record added"), "line {i}: {:?}", again.report.issues);
    }
}

#[test]
fn crlf_continuation_and_separator() {
    let crlf = VALID.replace('\n', "\r\n");
    assert_eq!(run(crlf.as_bytes(), None).report.exit_code(), 0);
    let cont = VALID.replace("PTR:1001|1|1|1.5|P||leak|||nA|0|5", "PTR:1001|1|1|1.5|P||leak|||\n nA|0|5");
    assert_eq!(run(cont.as_bytes(), None).report.exit_code(), 0);
    let sep = VALID.replace('|', "^");
    assert_eq!(run(sep.as_bytes(), None).report.exit_code(), 0);
}

#[test]
fn every_byte_flipped_never_panics() {
    let d = VALID.as_bytes();
    for i in 0..d.len() {
        let mut c = d.to_vec();
        c[i] ^= 0x15;
        let _ = run(&c, None);
    }
}

#[test]
fn atdf_files_joined_end_to_end_are_split() {
    let two = format!("{VALID}{VALID}");
    let o = run(two.as_bytes(), None);
    assert_eq!(o.pieces.len(), 2);
    assert_eq!(o.pieces[0], o.pieces[1]);
    assert_eq!(o.pieces[0], run(VALID.as_bytes(), None).output.unwrap());
    let o = run(two.as_bytes(), Some(Format::Stdf));
    assert_eq!(o.pieces.len(), 2);
}

/// Leaving clean parts in the input instead of holding their records must change nothing but memory use.
#[test]
fn folding_runs_gives_the_same_result() {
    fn same(label: &str, d: &[u8]) {
        for to in [None, Some(Format::Stdf)] {
            let on = repair_bytes("t", d, Some(Format::Atdf), &Options { audit_time: Some(1), to, ..Options::default() });
            let off = repair_bytes("t", d, Some(Format::Atdf), &Options { audit_time: Some(1), to, fold_runs: false, ..Options::default() });
            assert_eq!(on.pieces, off.pieces, "{label}: output differs");
            let key = |o: &stdf_repair::Outcome| {
                let mut v: Vec<String> = o.report.issues.iter().map(|i| format!("{:?}|{}|{:?}|{}|{:?}|{:?}", i.severity, i.rec, i.field, i.problem, i.action, i.at)).collect();
                v.sort();
                v
            };
            assert_eq!(key(&on), key(&off), "{label}: report differs");
            assert_eq!(on.report.records_read, off.report.records_read, "{label}: records read");
        }
    }
    let valid = VALID.as_bytes();
    same("valid", valid);
    for n in 0..valid.len() {
        same(&format!("cut at {n}"), &valid[..n]);
    }
    let lines: Vec<&str> = VALID.lines().collect();
    for k in 0..lines.len() {
        let without: String = lines.iter().enumerate().filter(|(i, _)| *i != k).map(|(_, l)| format!("{l}\n")).collect();
        same(&format!("without line {k}"), without.as_bytes());
        let mut twice = lines.clone();
        twice.insert(k, lines[k]);
        same(&format!("line {k} twice"), twice.join("\n").as_bytes());
        let mut moved = lines.clone();
        let l = moved.remove(k);
        moved.push(l);
        same(&format!("line {k} last"), moved.join("\n").as_bytes());
    }
    for i in 0..valid.len() {
        let mut c = valid.to_vec();
        c[i] ^= 0x15;
        same(&format!("byte {i} flipped"), &c);
    }
    same("crlf", VALID.replace('\n', "\r\n").as_bytes());
    same("two files", format!("{VALID}{VALID}").as_bytes());
}
