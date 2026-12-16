//! The ATDF view of the records, and edits made in ATDF terms.

mod common;
use serde_json::Value;
use stdf_tools::engine::{repair, Repaired};

const ATDF: &str = "FAR:A|4|2|S
MIR:LOT1|PART|JOB|NODE|TESTER|8:00:00 1-JAN-2020|8:00:00 1-JAN-2020|OP|P|1
PIR:1|1
PTR:100|1|1|1.5|P||vdd|||V|1|2
MPR:200|1|1|0,1|1.5,2|P||pins||||0|5
FTR:300|1|1|P||vec
PRR:1|1|A1|3|Q|1|1|2|3
TSR:|||
MRR:9:00:00 1-JAN-2020
";

fn load(text: &str, to: &str) -> Repaired {
    repair("t", std::sync::Arc::new(text.as_bytes().to_vec()), "auto", to, true, false, false, false, false, 0)
}

fn stdf_bytes() -> Vec<u8> {
    common::valid_records(common::E::Le).concat()
}

fn records(r: &Repaired, atdf: bool) -> Vec<Value> {
    let j: Value = serde_json::from_str(&r.records_json(0, 0, 1000, true, atdf)).unwrap();
    j["records"].as_array().unwrap().clone()
}

fn find(r: &Repaired, atdf: bool, name: &str) -> Value {
    records(r, atdf).into_iter().find(|x| x["name"] == name).unwrap_or_else(|| panic!("no {name}"))
}

fn field(rec: &Value, name: &str) -> Value {
    rec["fields"].as_array().unwrap().iter().find(|f| f["n"] == name).unwrap_or_else(|| panic!("no {name} in {rec}")).clone()
}

fn text(rec: &Value, name: &str) -> String {
    field(rec, name)["v"].as_str().unwrap_or("").to_string()
}

fn edit(r: &mut Repaired, name: &str, kind: &str, field: &str, value: &str) -> Result<(), String> {
    let i = find(r, true, name)["i"].as_u64().unwrap();
    r.apply_edits(0, &format!("{i}\t{kind}\t{field}\t{value}"), true, false, false, false, false, 0)
}

/// The STDF values of a record, without what only describes them.
fn stdf_values(r: &Repaired, name: &str) -> Vec<(String, Value)> {
    find(r, false, name)["fields"].as_array().unwrap().iter().map(|f| (f["n"].as_str().unwrap().to_string(), f["v"].clone())).collect()
}

fn changed(before: &[(String, Value)], after: &[(String, Value)]) -> Vec<String> {
    before.iter().zip(after).filter(|(a, b)| a.1 != b.1).map(|(a, _)| a.0.clone()).collect()
}

#[test]
fn the_view_shows_what_an_atdf_file_would_hold() {
    let stdf = repair("t.stdf", std::sync::Arc::new(stdf_bytes()), "auto", "keep", true, false, false, false, false, 0);
    let written = repair("t.stdf", std::sync::Arc::new(stdf_bytes()), "auto", "atdf", true, false, false, false, false, 0).piece(0);
    let written = String::from_utf8_lossy(&written).into_owned();
    let view = records(&stdf, true);
    let lines: Vec<&str> = written.lines().collect();
    assert_eq!(view.len(), lines.len());
    for (rec, line) in view.iter().zip(lines) {
        let (name, rest) = line.split_once(':').unwrap();
        assert_eq!(rec["name"], name);
        let mut shown: Vec<&str> = rec["fields"].as_array().unwrap().iter().map(|f| f["v"].as_str().unwrap_or("")).collect();
        while shown.last() == Some(&"") {
            shown.pop();
        }
        assert_eq!(shown.join("|"), rest, "{name}");
    }
}

#[test]
fn a_repair_marks_the_field_in_both_views() {
    let r = load(ATDF, "keep");
    let atdf = field(&find(&r, true, "PRR"), "Pass/Fail Code");
    assert_eq!(atdf["mark"], "defaulted");
    assert_eq!(atdf["missing"], true);
    let stdf = field(&find(&r, false, "PRR"), "PART_FLG");
    assert_eq!(stdf["mark"], "defaulted");
    assert!(stdf["alias"].as_array().unwrap().iter().any(|a| a == "Pass/Fail Code"));
}

#[test]
fn an_edit_changes_only_the_stdf_fields_behind_the_atdf_field() {
    for to in ["keep", "stdf"] {
        let mut r = load(ATDF, to);
        let before = stdf_values(&r, "PRR");
        edit(&mut r, "PRR", "atdf", "Pass/Fail Code", "F").unwrap();
        assert_eq!(text(&find(&r, true, "PRR"), "Pass/Fail Code"), "F");
        assert_eq!(changed(&before, &stdf_values(&r, "PRR")), ["PART_FLG"]);
        edit(&mut r, "PRR", "atdf", "Retest Code", "I").unwrap();
        let prr = find(&r, true, "PRR");
        assert_eq!((text(&prr, "Pass/Fail Code"), text(&prr, "Retest Code")), ("F".into(), "I".into()));

        let before = stdf_values(&r, "PTR");
        edit(&mut r, "PTR", "atdf", "Low Limit", "").unwrap();
        assert_eq!(changed(&before, &stdf_values(&r, "PTR")), ["OPT_FLAG", "LO_LIMIT"]);
        assert_eq!(text(&find(&r, true, "PTR"), "High Limit"), "2");
        edit(&mut r, "PTR", "atdf", "Low Limit", "0.5").unwrap();
        assert_eq!(text(&find(&r, true, "PTR"), "Low Limit"), "0.5");
    }
}

#[test]
fn a_flag_the_field_does_not_cover_stays_as_it_was() {
    let mut r = load(ATDF, "stdf");
    // "Low limit invalid" reads as a blank in ATDF, the same as "no low limit".
    let i = find(&r, false, "PTR")["i"].as_u64().unwrap();
    let flag = u8::from_str_radix(field(&find(&r, false, "PTR"), "OPT_FLAG")["v"].as_str().unwrap().trim_start_matches("0x"), 16).unwrap();
    r.apply_edits(0, &format!("{i}\tset\tOPT_FLAG\t{}", flag | 0x10), true, false, false, false, false, 0).unwrap();
    let before = stdf_values(&r, "PTR");
    edit(&mut r, "PTR", "atdf", "Pass/Fail Flag", "F").unwrap();
    assert_eq!(changed(&before, &stdf_values(&r, "PTR")), ["TEST_FLG"]);
}

#[test]
fn lists_and_shared_flags() {
    let mut r = load(ATDF, "keep");
    edit(&mut r, "MPR", "atdf", "Results Array", "3,4,5").unwrap();
    assert_eq!(text(&find(&r, true, "MPR"), "Results Array"), "3,4,5");
    assert_eq!(field(&find(&r, false, "MPR"), "RSLT_CNT")["v"], "3");
    edit(&mut r, "FTR", "atdf", "X Fail Addr.", "7").unwrap();
    let ftr = find(&r, true, "FTR");
    assert_eq!((text(&ftr, "X Fail Addr."), text(&ftr, "Y Fail Addr.")), ("7".into(), "0".into()));
    edit(&mut r, "FTR", "atdf", "Relative Addr.", "1A").unwrap();
    assert_eq!(field(&find(&r, false, "FTR"), "REL_VADR")["v"], "26");
    edit(&mut r, "TSR", "atdf", "Test Max", "4.5").unwrap();
    assert_eq!(text(&find(&r, true, "TSR"), "Test Max"), "4.5");
    assert_eq!(text(&find(&r, true, "TSR"), "Test Min"), "");
}

#[test]
fn text_the_reader_would_not_accept_is_refused() {
    let mut r = load(ATDF, "keep");
    let refused = |r: &mut Repaired, name: &str, f: &str, v: &str| edit(r, name, "atdf", f, v).unwrap_err();
    assert!(refused(&mut r, "PRR", "Pass/Fail Code", "Q").contains("Pass/Fail Code: \"Q\" is not P or F"));
    assert!(refused(&mut r, "PRR", "Head Number", "").contains("required field is empty"));
    assert!(refused(&mut r, "PTR", "Test Result", "high").contains("Test Result"));
    assert!(refused(&mut r, "MPR", "States Array", "0").contains("state(s)"));
    assert!(refused(&mut r, "MIR", "Lot ID", "a|b").contains('|'));
    assert!(refused(&mut r, "PRR", "PART_FLG", "1").contains("no ATDF field"));
    assert!(!r.edited());
    // The report speaks ATDF.
    edit(&mut r, "PRR", "atdf", "Abort Code", "Y").unwrap();
    assert!(r.report_text().contains("edited from blank to Y"), "{}", r.report_text());
}

#[test]
fn search_takes_atdf_names() {
    let mut r = load(ATDF, "keep");
    let count = |r: &mut Repaired, q: &str| serde_json::from_str::<Value>(&r.search(0, "", q, true)).unwrap()["count"].as_u64().unwrap();
    assert_eq!(count(&mut r, "Test Units=v"), 1);
    assert_eq!(count(&mut r, "UNITS=v"), 1);
    assert_eq!(count(&mut r, "vec"), 1);
}
