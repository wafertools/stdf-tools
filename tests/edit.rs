//! The record editor: edits are checked, applied to the bytes, and leave a file that repairs to itself.

mod common;
use common::E;
use stdf_repair::check::Options;
use stdf_repair::edit::{patch, validate, values, Change, Edit};
use stdf_repair::record::Order;
use stdf_repair::{repair_bytes, Format};

fn opts() -> Options {
    Options { audit_time: None, ..Options::default() }
}

fn order(e: E) -> Order {
    if matches!(e, E::Le) {
        Order::Le
    } else {
        Order::Be
    }
}

fn piece(e: E) -> Vec<u8> {
    let out = repair_bytes("t", &common::valid_file(e), Some(Format::Stdf), &opts());
    assert_eq!(out.report.exit_code(), 0, "the fixture must be clean");
    out.pieces[0].clone()
}

/// The fixture with an SDR (it holds a list) after the MIR.
fn piece_with_sdr(e: E) -> Vec<u8> {
    let mut recs = common::valid_records(e);
    let sdr = common::body(e, |w| {
        w.u1(1);
        w.u1(1);
        w.u1(4);
        for s in 1..=4 {
            w.u1(s);
        }
        for _ in 0..16 {
            w.cn("");
        }
    });
    recs.insert(2, common::rec(e, 1, 80, &sdr));
    let out = repair_bytes("t", &recs.concat(), Some(Format::Stdf), &opts());
    assert_eq!(out.report.exit_code(), 0, "{:?}", out.report.issues);
    out.pieces[0].clone()
}

fn count(p: &[u8], o: Order, f: Format) -> usize {
    (0..).take_while(|&i| values(p, f, o, i).is_some()).count()
}

fn set(index: usize, field: &str, text: &str) -> Edit {
    Edit { index, field: field.into(), change: Change::Set(text.into()) }
}

/// Writing back the value a field already shows must change nothing, for every field of every record.
#[test]
fn identity_edit_leaves_bytes_unchanged() {
    for e in [E::Le, E::Be] {
        let p = piece_with_sdr(e);
        let o = order(e);
        let mut checked = 0;
        for i in 0..count(&p, o, Format::Stdf) {
            let (name, fields) = values(&p, Format::Stdf, o, i).unwrap();
            for (f, text, ro) in fields {
                let (Some(text), None) = (text, ro) else { continue };
                let r = patch(&p, Format::Stdf, o, &[set(i, &f, &text)]);
                let r = r.unwrap_or_else(|err| panic!("{name}.{f} = {text:?} refused: {:?}", err));
                assert_eq!(r.bytes, p, "{name}.{f} = {text:?} changed the file");
                checked += 1;
            }
        }
        assert!(checked > 100, "only {checked} fields checked");
    }
}

#[test]
fn a_changed_value_is_the_only_change() {
    let p = piece(E::Le);
    let idx = (0..count(&p, Order::Le, Format::Stdf)).find(|&i| values(&p, Format::Stdf, Order::Le, i).unwrap().0 == "PTR").unwrap();
    let r = patch(&p, Format::Stdf, Order::Le, &[set(idx, "RESULT", "2.5")]).unwrap();
    assert_eq!(r.bytes.len(), p.len());
    let (_, f) = values(&r.bytes, Format::Stdf, Order::Le, idx).unwrap();
    assert_eq!(f.iter().find(|x| x.0 == "RESULT").unwrap().1.as_deref(), Some("2.5"));
    let diff = p.iter().zip(&r.bytes).filter(|(a, b)| a != b).count();
    assert!(diff > 0 && diff <= 4, "{diff} bytes differ");
    assert_eq!(r.notes.len(), 1);
}

#[test]
fn invalid_values_are_refused_with_a_reason() {
    let p = piece_with_sdr(E::Le);
    let o = Order::Le;
    let find = |n: &str| (0..count(&p, o, Format::Stdf)).find(|&i| values(&p, Format::Stdf, o, i).unwrap().0 == n).unwrap();
    let (ptr, mir, wir, sdr) = (find("PTR"), find("MIR"), find("WIR"), find("SDR"));
    let bad = [
        (ptr, "RESULT", "abc"),
        (ptr, "RESULT", "nan"),
        (ptr, "RESULT", "inf"),
        (ptr, "HEAD_NUM", "256"),
        (ptr, "HEAD_NUM", "-1"),
        (ptr, "SITE_NUM", "1.5"),
        (ptr, "TEST_NUM", "4294967296"),
        (ptr, "TEST_TXT", &"x".repeat(256)),
        (ptr, "TEST_TXT", "tab\there"),
        (mir, "MODE_COD", "ab"),
        (mir, "MODE_COD", "Z"),
        (wir, "START_T", "yesterday"),
        (sdr, "SITE_NUM", "1,2,x"),
        (sdr, "SITE_NUM", "1,70000"),
    ];
    for (i, f, t) in bad {
        let r = validate(&p, Format::Stdf, o, i, f, &Change::Set(t.into()));
        assert!(r.is_err(), "{f} = {t:?} was accepted");
        assert!(!r.unwrap_err().is_empty());
    }
    // Fields that cannot be edited, and fields that are required.
    assert!(validate(&p, Format::Stdf, o, 0, "CPU_TYPE", &Change::Set("1".into())).is_err());
    assert!(validate(&p, Format::Stdf, o, sdr, "SITE_CNT", &Change::Set("9".into())).is_err());
    assert!(validate(&p, Format::Stdf, o, wir, "HEAD_NUM", &Change::Missing).is_err());
    assert!(validate(&p, Format::Stdf, o, 9999, "X", &Change::Missing).is_err());
    assert!(validate(&p, Format::Stdf, o, mir, "NOPE", &Change::Set("1".into())).is_err());
}

#[test]
fn editing_a_list_keeps_its_count() {
    let p = piece_with_sdr(E::Le);
    let o = Order::Le;
    let sdr = (0..count(&p, o, Format::Stdf)).find(|&i| values(&p, Format::Stdf, o, i).unwrap().0 == "SDR").unwrap();
    let r = patch(&p, Format::Stdf, o, &[set(sdr, "SITE_NUM", "[7, 8]")]).unwrap();
    let (_, f) = values(&r.bytes, Format::Stdf, o, sdr).unwrap();
    let get = |n: &str| f.iter().find(|x| x.0 == n).unwrap().1.clone();
    assert_eq!(get("SITE_CNT").as_deref(), Some("2"));
    assert_eq!(get("SITE_NUM").as_deref(), Some("[7, 8]"));
    let again = repair_bytes("t", &r.bytes, Some(Format::Stdf), &opts());
    assert_eq!(again.report.exit_code(), 0);
    assert_eq!(again.pieces[0], r.bytes);
}

#[test]
fn a_missing_value_sets_the_specs_encoding() {
    let p = piece(E::Be);
    let o = Order::Be;
    let mir = (0..count(&p, o, Format::Stdf)).find(|&i| values(&p, Format::Stdf, o, i).unwrap().0 == "MIR").unwrap();
    let r = patch(&p, Format::Stdf, o, &[Edit { index: mir, field: "LOT_ID".into(), change: Change::Missing }]);
    assert!(r.is_err(), "LOT_ID is required");
    let r = patch(&p, Format::Stdf, o, &[Edit { index: mir, field: "JOB_REV".into(), change: Change::Missing }]).unwrap();
    let again = repair_bytes("t", &r.bytes, Some(Format::Stdf), &opts());
    assert_eq!(again.report.exit_code(), 0);
}

/// Deleting any one record leaves a file that repairs without a crash, and repairing the result changes nothing more.
#[test]
fn deleting_each_record_gives_a_consistent_file() {
    for e in [E::Le, E::Be] {
        let p = piece(e);
        let o = order(e);
        let n = count(&p, o, Format::Stdf);
        for i in 0..n {
            let r = patch(&p, Format::Stdf, o, &[Edit { index: i, field: String::new(), change: Change::Delete }]).unwrap();
            assert_eq!(count(&r.bytes, o, Format::Stdf), n - 1);
            let first = repair_bytes("t", &r.bytes, Some(Format::Stdf), &Options { audit_time: Some(1), ..Options::default() });
            assert!(first.report.fatal.is_none() || i < 2, "delete {i}: {:?}", first.report.fatal);
            if first.report.fatal.is_some() {
                continue;
            }
            let second = repair_bytes("t", &first.pieces[0], Some(Format::Stdf), &Options { audit_time: Some(1), ..Options::default() });
            assert_eq!(second.pieces[0], first.pieces[0], "delete {i}: not stable");
            assert_eq!(second.report.exit_code(), 0, "delete {i}: second repair still finds problems");
        }
    }
}

#[test]
fn edits_to_missing_records_or_a_second_error_change_nothing() {
    let p = piece(E::Le);
    let r = patch(&p, Format::Stdf, Order::Le, &[set(5000, "X", "1")]);
    assert!(r.is_err());
    let ptr = (0..count(&p, Order::Le, Format::Stdf)).find(|&i| values(&p, Format::Stdf, Order::Le, i).unwrap().0 == "PTR").unwrap();
    let r = patch(&p, Format::Stdf, Order::Le, &[set(ptr, "RESULT", "1"), set(ptr, "HEAD_NUM", "999")]);
    assert!(r.is_err(), "one bad edit refuses the whole batch");
}

/// The same property over every example input, after repair: damaged files give records of many kinds.
#[test]
fn identity_edit_over_the_example_files() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/input");
    let (mut ok, mut refused, mut files) = (0, 0, 0);
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("stdf") {
            continue;
        }
        let out = repair_bytes("t", &std::fs::read(&path).unwrap(), Some(Format::Stdf), &opts());
        let Some(p) = out.pieces.first() else { continue };
        files += 1;
        let o = out.order;
        for i in 0..count(p, o, Format::Stdf) {
            let (name, fields) = values(p, Format::Stdf, o, i).unwrap();
            for (f, text, ro) in fields {
                let (Some(text), None) = (text, ro) else { continue };
                match patch(p, Format::Stdf, o, &[set(i, &f, &text)]) {
                    Ok(r) => {
                        assert_eq!(&r.bytes, p, "{:?}: {name}.{f} = {text:?} changed the file", path.file_name());
                        ok += 1;
                    }
                    Err(e) => {
                        assert!(!e[0].message.is_empty());
                        refused += 1;
                    }
                }
            }
        }
    }
    assert!(files > 10 && ok > 500, "{files} files, {ok} fields");
    eprintln!("{files} files, {ok} identity edits accepted, {refused} refused by a value check");
    // A refusal means the value breaks a check the repair keeps and reports, so the number stays small.
    assert!(refused * 20 < ok, "too many refusals: {refused} of {}", ok + refused);
}

/// A date and time can be typed in place of the seconds; no time zone is applied (STDF V4 p.8).
#[test]
fn a_date_and_time_can_be_typed() {
    for (e, o) in [(E::Le, Order::Le), (E::Be, Order::Be)] {
        let p = piece(e);
        let idx = (0..count(&p, o, Format::Stdf)).find(|&i| values(&p, Format::Stdf, o, i).unwrap().0 == "MIR").unwrap();
        for text in ["2020-01-01 08:00:00", "2020-01-01T08:00", "8:00:00 1-JAN-2020", "1577865600"] {
            let r = patch(&p, Format::Stdf, o, &[set(idx, "START_T", text)]).unwrap();
            let (_, f) = values(&r.bytes, Format::Stdf, o, idx).unwrap();
            assert_eq!(f.iter().find(|x| x.0 == "START_T").unwrap().1.as_deref(), Some("1577865600"), "{text}");
        }
        for bad in ["2020-02-30 08:00:00", "2020-01-01 25:00:00", "yesterday"] {
            let err = patch(&p, Format::Stdf, o, &[set(idx, "START_T", bad)]).err().expect(bad);
            assert!(err[0].message.contains("not a"), "{bad}: {}", err[0].message);
        }
        // TEST_T is a duration, so a date is not accepted there.
        let prr = (0..count(&p, o, Format::Stdf)).find(|&i| values(&p, Format::Stdf, o, i).unwrap().0 == "PRR").unwrap();
        assert!(patch(&p, Format::Stdf, o, &[set(prr, "TEST_T", "2020-01-01 08:00:00")]).is_err());
    }
}

/// Flag bytes: bits can be set, and a reserved bit must keep the value the spec gives it.
#[test]
fn flag_bits_follow_the_spec() {
    for (e, o) in [(E::Le, Order::Le), (E::Be, Order::Be)] {
        let p = piece(e);
        let prr = (0..count(&p, o, Format::Stdf)).find(|&i| values(&p, Format::Stdf, o, i).unwrap().0 == "PRR").unwrap();
        let r = patch(&p, Format::Stdf, o, &[set(prr, "PART_FLG", "0x08")]).unwrap();
        let (_, f) = values(&r.bytes, Format::Stdf, o, prr).unwrap();
        assert_eq!(f.iter().find(|x| x.0 == "PART_FLG").unwrap().1.as_deref(), Some("0x08"));
        // Bits 5 to 7 of PART_FLG are reserved and must be 0 (STDF V4 p.41-42).
        let err = patch(&p, Format::Stdf, o, &[set(prr, "PART_FLG", "0x28")]).err().unwrap();
        assert!(err[0].message.contains("bit 5") && err[0].message.contains("must be 0"), "{}", err[0].message);
    }
}
