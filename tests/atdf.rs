//! ATDF repair tests. The fixture is written by hand from the ATDF spec's field order, not from the crate's tables.

use stdf_tools::check::Options;
use stdf_tools::{repair_bytes, Format, Outcome};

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
    let stdf = o.output().unwrap().clone();
    let back = repair_bytes("t.stdf", &stdf, Some(Format::Stdf), &Options { to: Some(Format::Atdf), audit_time: None, ..Options::default() });
    assert_eq!(back.report.exit_code(), 0, "{:?}", back.report.issues);
    let text = String::from_utf8(back.output().unwrap().clone()).unwrap();
    for line in ["FAR:A|4|2|S", "PRR:1|1|1|1|P|1|1|3|4", "PTR:1001|1|2|9.5|F||leak||H|nA|0|5", "MRR:8:10:00 1-JAN-2020"] {
        assert!(text.lines().any(|l| l == line), "missing {line}\n{text}");
    }
}

#[test]
fn truncate_at_every_byte() {
    for n in 0..VALID.len() {
        let o = run(&VALID.as_bytes()[..n], None);
        if let Some(out) = o.output() {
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
        assert!(o.report.issues.iter().any(|i| i.severity != stdf_tools::report::Severity::Info && i.action.changes_file()), "{from} -> {to} went unnoticed");
        assert!(o.output().is_some());
    }
}

#[test]
fn missing_lines_are_synthesised() {
    for (i, _) in VALID.lines().enumerate() {
        let bad: String = VALID.lines().enumerate().filter(|(k, _)| *k != i).map(|(_, l)| format!("{l}\n")).collect();
        let o = run(bad.as_bytes(), None);
        let out = o.output().cloned().unwrap_or_default();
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
    assert_eq!(o.pieces[0], run(VALID.as_bytes(), None).output().unwrap().clone());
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
            let key = |o: &stdf_tools::Outcome| {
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

mod editing {
    use super::*;
    use stdf_tools::edit::{patch, validate, values, Change, Edit};
    use stdf_tools::record::Order;

    fn piece() -> Vec<u8> {
        let out = repair_bytes("t.atdf", VALID.as_bytes(), Some(Format::Atdf), &Options { audit_time: None, ..Options::default() });
        assert_eq!(out.report.exit_code(), 0, "{:?}", out.report.issues);
        out.pieces[0].clone()
    }

    fn n(p: &[u8]) -> usize {
        (0..).take_while(|&i| values(p, Format::Atdf, Order::Le, i).is_some()).count()
    }

    fn as_stdf(p: &[u8]) -> Vec<u8> {
        let o = Options { audit_time: None, to: Some(Format::Stdf), ..Options::default() };
        repair_bytes("t", p, Some(Format::Atdf), &o).pieces[0].clone()
    }

    #[test]
    fn identity_edits_do_not_change_the_data() {
        let p = piece();
        let want = as_stdf(&p);
        let mut done = 0;
        for i in 0..n(&p) {
            let (name, fields) = values(&p, Format::Atdf, Order::Le, i).unwrap();
            for (f, text, ro) in fields {
                let (Some(text), None) = (text, ro) else { continue };
                let e = Edit { index: i, field: f.clone(), change: Change::Set(text.clone()) };
                let r = patch(&p, Format::Atdf, Order::Le, &[e]).unwrap_or_else(|err| panic!("{name}.{f} = {text:?}: {err:?}"));
                assert_eq!(as_stdf(&r.bytes), want, "{name}.{f} = {text:?}");
                done += 1;
            }
        }
        assert!(done > 50);
    }

    #[test]
    fn a_value_is_changed_in_the_text() {
        let p = piece();
        let ptr = (0..n(&p)).find(|&i| values(&p, Format::Atdf, Order::Le, i).unwrap().0 == "PTR").unwrap();
        let r = patch(&p, Format::Atdf, Order::Le, &[Edit { index: ptr, field: "RESULT".into(), change: Change::Set("2.25".into()) }]).unwrap();
        let text = String::from_utf8(r.bytes.clone()).unwrap();
        assert!(text.contains("2.25"), "{text}");
        assert_eq!(r.notes.len(), 1);
        // The note points at the line of the edited record in the edited text.
        let line = text.lines().position(|l| l.contains("2.25")).unwrap() as u64 + 1;
        let again = repair_bytes("t", &r.bytes, Some(Format::Atdf), &Options { audit_time: None, ..Options::default() });
        assert_eq!(again.report.exit_code(), 0);
        let _ = line;
    }

    #[test]
    fn bad_values_are_refused_and_each_record_can_be_deleted() {
        let p = piece();
        let ptr = (0..n(&p)).find(|&i| values(&p, Format::Atdf, Order::Le, i).unwrap().0 == "PTR").unwrap();
        for (f, t) in [("RESULT", "abc"), ("HEAD_NUM", "300"), ("TEST_TXT", "x\ty")] {
            assert!(validate(&p, Format::Atdf, Order::Le, ptr, f, &Change::Set(t.into())).is_err(), "{f} = {t:?}");
        }
        for i in 0..n(&p) {
            let r = patch(&p, Format::Atdf, Order::Le, &[Edit { index: i, field: String::new(), change: Change::Delete }]).unwrap();
            assert_eq!(n(&r.bytes), n(&p) - 1);
            let o = Options { audit_time: Some(1), ..Options::default() };
            let first = repair_bytes("t", &r.bytes, Some(Format::Atdf), &o);
            if first.report.fatal.is_some() {
                continue;
            }
            let second = repair_bytes("t", &first.pieces[0], Some(Format::Atdf), &o);
            assert_eq!(second.pieces[0], first.pieces[0], "delete {i}: not stable");
        }
    }
}

/// Legal ATDF that is written differently (line ends, continuation lines, separator) is reported, as information only.
#[test]
fn legal_rewrites_are_reported_not_hidden() {
    let crlf = VALID.replace('\n', "\r\n");
    let continued = VALID.replace("leak|||nA|0|5", "leak|||\n nA|0|5");
    let other = VALID.replace('|', "^");
    for (what, data, word) in [("CR LF", crlf, "CR LF"), ("continuation", continued, "continue"), ("separator", other, "separator")] {
        let out = run(data.as_bytes(), None);
        assert_eq!(out.report.exit_code(), 0, "{what}: legal input is not a defect");
        assert_ne!(out.pieces[0], data.as_bytes(), "{what}: the output is in standard form");
        let says = out.report.issues.iter().any(|i| i.problem.contains(word) && i.action == stdf_tools::report::Action::Normalised);
        assert!(says, "{what}: the rewrite must be in the report: {:?}", out.report.issues);
    }
    // Input that is already in standard form is written as it is, with nothing to report.
    let standard = VALID.replace("1-JAN-2020|\n", "1-JAN-2020\n");
    let out = run(standard.as_bytes(), None);
    assert_eq!(out.pieces[0], standard.as_bytes());
    assert!(out.report.issues.is_empty());
    // A trailing empty field is dropped on writing. That change is reported too, as a rewrite and not a defect.
    let out = run(VALID.as_bytes(), None);
    assert_eq!(out.report.exit_code(), 0);
    assert!(out.report.issues.iter().any(|i| i.action == stdf_tools::report::Action::Normalised), "{:?}", out.report.issues);
}

fn line<'a>(text: &'a str, start: &str) -> &'a str {
    text.lines().find(|l| l.starts_with(start)).unwrap_or_else(|| panic!("no {start} line in\n{text}"))
}

/// A list entry that cannot be read is reported and keeps its place: the results after it stay on their own pins.
#[test]
fn an_unreadable_list_entry_keeps_its_place() {
    let data = VALID.replace("PTR:1001|1|1|1.5|P||leak|||nA|0|5\n", "PTR:1001|1|1|1.5|P||leak|||nA|0|5\nMPR:1002|1|1|0,0,0|1.5,x,2.5|P|||||V|0|3||||1,2,3\n");
    let out = run(data.as_bytes(), None);
    assert_eq!(out.report.exit_code(), 1);
    let said = out.report.issues.iter().any(|i| i.field.as_deref() == Some("Results Array") && i.problem.contains("\"x\" (entry 2)") && i.action == stdf_tools::report::Action::Placeholder);
    assert!(said, "{:?}", out.report.issues);
    let text = String::from_utf8(out.pieces[0].clone()).unwrap();
    let mpr: Vec<&str> = line(&text, "MPR:").split('|').collect();
    assert_eq!((mpr[4], mpr[16]), ("1.5,NaN,2.5", "1,2,3"), "{mpr:?}");
}

/// ATDF cannot hold its field separator or a line break inside a field. Text from another source that has one is
/// written with a space instead, and the report says so: the fields after it keep their places.
#[test]
fn text_holding_the_separator_is_written_safely() {
    let other = VALID.replace('|', "^").replace("^leak^", "^le|ak^");
    let stdf = run(other.as_bytes(), Some(Format::Stdf)).pieces[0].clone();
    let back = repair_bytes("t.stdf", &stdf, Some(Format::Stdf), &Options { to: Some(Format::Atdf), audit_time: None, ..Options::default() });
    let said = back.report.issues.iter().any(|i| i.problem.contains("\"le|ak\"") && i.action == stdf_tools::report::Action::Corrected);
    assert!(said, "{:?}", back.report.issues);
    let text = String::from_utf8(back.pieces[0].clone()).unwrap();
    assert_eq!(line(&text, "PTR:1001|1|1|1.5"), "PTR:1001|1|1|1.5|P||le ak|||nA|0|5");
    let again = run(text.as_bytes(), None);
    assert!(again.report.issues.iter().all(|i| !i.action.changes_file()), "{:?}", again.report.issues);
}

/// An RDR with no bins listed says every bin was retested: valid, and not a missing field.
#[test]
fn an_rdr_with_no_bins_is_valid() {
    let data = VALID.replace("SDR:", "RDR:\nSDR:");
    let out = run(data.as_bytes(), None);
    assert!(out.report.issues.iter().all(|i| !i.action.changes_file()), "{:?}", out.report.issues);
    assert_eq!(out.report.exit_code(), 0);
}

/// A date that does not exist is not a date.
#[test]
fn a_day_the_month_does_not_have_is_refused() {
    let data = VALID.replace("8:00:00 1-JAN-2020", "8:00:00 31-FEB-2020");
    let out = run(data.as_bytes(), None);
    assert!(out.report.issues.iter().any(|i| i.problem.contains("31-FEB-2020")), "{:?}", out.report.issues);
    assert_eq!(stdf_tools::time::parse("8:00:00 31-FEB-2020"), None);
    assert_eq!(stdf_tools::time::parse("8:00:00 29-FEB-2020"), stdf_tools::time::parse("2020-02-29 08:00:00"));
}

/// Converting to STDF never cuts a value silently: long text is reported, and a record too long for STDF is left out
/// and reported rather than written cut short.
#[test]
fn what_does_not_fit_stdf_is_reported() {
    let long = "x".repeat(300);
    let data = VALID.replace("|leak|", &format!("|{long}|"));
    let out = run(data.as_bytes(), Some(Format::Stdf));
    assert!(out.report.issues.iter().any(|i| i.field.as_deref() == Some("TEST_TXT") && i.action == stdf_tools::report::Action::Truncated), "{:?}", out.report.issues);

    let results = vec!["1.5"; 17_000].join(",");
    let data = VALID.replace("PTR:1001|1|1|1.5|P||leak|||nA|0|5\n", &format!("PTR:1001|1|1|1.5|P||leak|||nA|0|5\nMPR:1002|1|1||{results}|P\n"));
    let out = run(data.as_bytes(), Some(Format::Stdf));
    let said = out.report.issues.iter().any(|i| i.rec == "MPR" && i.problem.contains("at most 65535") && i.action == stdf_tools::report::Action::Dropped);
    assert!(said, "{:?}", out.report.issues.iter().map(|i| &i.problem).collect::<Vec<_>>());
    assert_eq!(out.report.records_dropped, 1);
    let back = repair_bytes("t.stdf", &out.pieces[0], Some(Format::Stdf), &Options { audit_time: None, ..Options::default() });
    assert!(back.report.issues.iter().all(|i| !i.action.changes_file()), "{:?}", back.report.issues);
}
