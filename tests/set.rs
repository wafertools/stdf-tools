//! Setting lot and wafer values by name in a file as it stands.

mod common;
use common::E;
use stdf_tools::check::Options;
use stdf_tools::record::Order;
use stdf_tools::set::{set_values, Sets};
use stdf_tools::{edit, repair_bytes, Format};

fn sets(list: &[&str], wafer: Option<&str>) -> Sets {
    let mut s = Sets { wafer: wafer.map(String::from), ..Sets::default() };
    for l in list {
        s.push(l).unwrap();
    }
    s
}

fn repair(data: &[u8], to: Option<Format>) -> stdf_tools::Outcome {
    repair_bytes("t", data, None, &Options { to, ..Options::default() })
}

/// The file with the values set, with its audit record.
fn set(data: &[u8], s: &Sets) -> Result<Vec<u8>, String> {
    let (out, report) = set_values("t", data, None, s, Some(1_700_000_000));
    out.ok_or_else(|| report.fatal.unwrap())
}

fn order(e: E) -> Order {
    if e == E::Le {
        Order::Le
    } else {
        Order::Be
    }
}

/// The value of `field` in every record called `record`.
fn get(data: &[u8], format: Format, o: Order, record: &str, field: &str) -> Vec<String> {
    (0..)
        .map_while(|i| edit::values(data, format, o, i))
        .filter(|(name, _)| name == record)
        .map(|(_, f)| f.into_iter().find(|f| f.0 == field).and_then(|f| f.1).unwrap_or_default())
        .collect()
}

/// The clean fixture with its wafer (WIR to WRR) a second time.
fn two_wafers(e: E, second: &str) -> Vec<u8> {
    let mut recs = common::valid_records(e);
    let at = |t: u8, s: u8, r: &[Vec<u8>]| r.iter().position(|r| r[2] == t && r[3] == s).unwrap();
    let (from, to) = (at(2, 10, &recs), at(2, 20, &recs));
    let copy: Vec<Vec<u8>> = recs[from..=to].to_vec();
    recs.splice(to + 1..to + 1, copy);
    let data = repair(&recs.concat(), None).pieces[0].clone();
    let first = get(&data, Format::Stdf, order(e), "WIR", "WAFER_ID")[0].clone();
    // Name the second pair by position: the two have one ID until then.
    let index = |n: &str| (0..).map_while(|i| edit::values(&data, Format::Stdf, order(e), i).map(|v| (i, v.0))).filter(|v| v.1 == n).nth(1).unwrap().0;
    let edits: Vec<edit::Edit> = ["WIR", "WRR"].iter().map(|n| edit::Edit { index: index(n), field: "WAFER_ID".into(), change: edit::Change::Set(second.into()) }).collect();
    assert_ne!(first, second);
    edit::patch(&data, Format::Stdf, order(e), &edits).unwrap().bytes
}

#[test]
fn names_are_taken_in_either_case_and_values_as_given() {
    let p = &set(&common::valid_file(E::Le), &sets(&["mir.lot_id=Abc132", "Mir.JOB_nam=a=b c"], None)).unwrap();
    assert_eq!(get(p, Format::Stdf, Order::Le, "MIR", "LOT_ID"), ["Abc132"]);
    assert_eq!(get(p, Format::Stdf, Order::Le, "MIR", "JOB_NAM"), ["a=b c"]);
    // One audit record, naming the fields and not the values.
    let cmd = get(p, Format::Stdf, Order::Le, "ATR", "CMD_LINE");
    assert_eq!(cmd.len(), 1);
    assert!(cmd[0].contains("edited MIR.LOT_ID, MIR.JOB_NAM") && !cmd[0].contains("Abc132"), "{}", cmd[0]);
    // The result repairs to itself.
    assert_eq!(repair(p, None).pieces[0], *p);
}

#[test]
fn bad_names_are_refused() {
    let mut s = Sets::default();
    for bad in ["mir.lot_id", "lot_id=1", "ptr.result=1", "mir.no_such=1"] {
        assert!(s.push(bad).is_err(), "{bad}");
    }
    s.push("wir.wafer_id=1").unwrap();
    assert!(s.push("WRR.WAFER_ID=2").is_err());
}

#[test]
fn a_wafer_id_is_set_in_both_its_records() {
    for e in [E::Le, E::Be] {
        let out = set(&common::valid_file(e), &sets(&["wrr.wafer_id=W9"], None)).unwrap();
        for r in ["WIR", "WRR"] {
            assert_eq!(get(&out, Format::Stdf, order(e), r, "WAFER_ID"), ["W9"], "{r}");
        }
    }
}

#[test]
fn several_wafers_need_a_selector() {
    let data = two_wafers(E::Le, "SECOND");
    let error = set(&data, &sets(&["wir.wafer_id=W9"], None)).unwrap_err();
    assert!(error.contains("2 wafers"), "{error}");
    let out = set(&data, &sets(&["wir.wafer_id=W9"], Some("SECOND"))).unwrap();
    let ids = get(&out, Format::Stdf, Order::Le, "WRR", "WAFER_ID");
    assert_eq!(ids[1], "W9");
    assert_ne!(ids[0], "W9");
    assert!(set(&data, &sets(&["wir.wafer_id=W9"], Some("NONE"))).is_err());
}

#[test]
fn a_missing_record_or_wrong_value_makes_no_file() {
    for list in ["sdr.hand_id=H1", "mir.stat_num=999", "mir.setup_t=yesterday"] {
        assert!(set(&common::valid_file(E::Le), &sets(&[list], None)).is_err(), "{list}");
    }
}

#[test]
fn set_changes_nothing_else() {
    for e in [E::Le, E::Be] {
        // A file a repair would change: its MRR is gone.
        let mut recs = common::valid_records(e);
        recs.pop();
        let data = recs.concat();
        let (out, report) = set_values("t", &data, None, &sets(&["mir.lot_id=NEW"], None), None);
        let out = out.unwrap_or_else(|| panic!("{:?}", report.fatal));
        assert_eq!(get(&out, Format::Stdf, order(e), "MIR", "LOT_ID"), ["NEW"]);
        assert!(get(&out, Format::Stdf, order(e), "MRR", "FINISH_T").is_empty());
        // Every record but the MIR is as it was.
        assert_eq!(out[..6], data[..6]);
        let tail: usize = recs[2..].iter().map(Vec::len).sum();
        assert_eq!(out[out.len() - tail..], data[data.len() - tail..]);

        let (audited, report) = set_values("t", &data, None, &sets(&["mir.lot_id=NEW"], None), Some(1_700_000_000));
        let audited = audited.unwrap();
        assert_eq!(get(&audited, Format::Stdf, order(e), "ATR", "CMD_LINE").len(), 1);
        let at = report.issues.iter().find(|i| i.field.as_deref() == Some("LOT_ID")).unwrap().at.unwrap() as usize;
        assert_eq!(audited[at + 2..at + 4], [1, 10], "the report points at the MIR");
    }
}

#[test]
fn set_refuses_a_damaged_file() {
    let data = common::valid_file(E::Le);
    for bad in [&data[..data.len() - 3], &data[6..]] {
        let (out, report) = set_values("t", bad, Some(Format::Stdf), &sets(&["mir.lot_id=NEW"], None), None);
        assert!(out.is_none() && report.fatal.unwrap().contains("repair it first"));
    }
}

#[test]
fn atdf_is_set_both_ways() {
    let atdf = repair(&common::valid_file(E::Le), Some(Format::Atdf)).pieces[0].clone();
    let s = sets(&["mir.lot_id=NEW"], None);
    assert_eq!(get(&set(&atdf, &s).unwrap(), Format::Atdf, Order::Le, "MIR", "LOT_ID"), ["NEW"]);

    // CR LF line ends stay, on the changed line too.
    let crlf = String::from_utf8(atdf).unwrap().replace('\n', "\r\n").into_bytes();
    let (out, report) = set_values("t", &crlf, None, &s, Some(1_700_000_000));
    let out = String::from_utf8(out.unwrap_or_else(|| panic!("{:?}", report.fatal))).unwrap();
    assert_eq!(out.matches("\r\n").count(), out.matches('\n').count());
    let before = String::from_utf8(crlf.clone()).unwrap();
    let changed: Vec<&str> = out.lines().filter(|l| !before.lines().any(|b| b == *l)).collect();
    assert_eq!(changed.len(), 2, "the ATR and the MIR: {changed:?}");

    let (out, _) = set_values("t", &crlf, None, &sets(&["mir.lot_id=a|b"], None), None);
    assert!(out.is_none());
}

/// The clean fixture without its WIR and WRR.
fn no_wafer(e: E) -> Vec<u8> {
    let recs = common::valid_records(e);
    recs.into_iter().filter(|r| !(r[2] == 2 && (r[3] == 10 || r[3] == 20))).flatten().collect()
}

#[test]
fn a_missing_wafer_pair_is_added() {
    let s = sets(&["wir.wafer_id=W7", "wrr.fabwf_id=F1"], None);
    for e in [E::Le, E::Be] {
        let atdf = repair(&no_wafer(e), Some(Format::Atdf)).pieces[0].clone();
        for (data, format) in [(no_wafer(e), Format::Stdf), (atdf, Format::Atdf)] {
            let o = if format == Format::Atdf { Order::Le } else { order(e) };
            let out = set(&data, &s).unwrap_or_else(|e| panic!("{format:?}: {e}"));
            for r in ["WIR", "WRR"] {
                assert_eq!(get(&out, format, o, r, "WAFER_ID"), ["W7"], "{format:?} {r}");
            }
            assert_eq!(get(&out, format, o, "WIR", "START_T"), get(&out, format, o, "MIR", "START_T"));
            assert_eq!(get(&out, format, o, "WRR", "FINISH_T"), get(&out, format, o, "MRR", "FINISH_T"));
            assert_eq!(get(&out, format, o, "WRR", "PART_CNT"), ["4"]);
            assert_eq!(get(&out, format, o, "WRR", "FABWF_ID"), ["F1"]);
            assert!(get(&out, format, o, "ATR", "CMD_LINE")[0].contains("added WIR, WRR"));
            // Where the repair would put them: it finds nothing to move or add.
            let again = repair(&out, None);
            assert_eq!(again.report.exit_code(), 0, "{format:?}: {:?}", again.report.issues);
            assert_eq!(again.pieces[0], out, "{format:?}");
        }
    }
    // Lot times set in the same run are the ones the wafer gets.
    let timed = sets(&["wir.wafer_id=W7", "mir.start_t=2020-01-31 08:00:00", "mrr.finish_t=2020-01-31 09:00:00"], None);
    let out = set(&no_wafer(E::Le), &timed).unwrap();
    for (a, b, field) in [("WIR", "MIR", "START_T"), ("WRR", "MRR", "FINISH_T")] {
        assert_eq!(get(&out, Format::Stdf, Order::Le, a, field), get(&out, Format::Stdf, Order::Le, b, field), "{a}");
    }
    // Not added to pick among wafers that are not there.
    assert!(set(&no_wafer(E::Le), &sets(&["wir.wafer_id=W7"], Some("W1"))).is_err());
}

#[test]
fn command_line() {
    let dir = std::env::temp_dir().join(format!("stdf-set-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (input, output) = (dir.join("in.stdf"), dir.join("out.stdf"));
    std::fs::write(&input, common::valid_file(E::Le)).unwrap();
    let run = |args: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_stdf-tools")).arg("set").arg(&input).args(args).output().unwrap()
    };
    let o = run(&["mir.lot_id=NEW", "-o", output.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(0), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(get(&std::fs::read(&output).unwrap(), Format::Stdf, Order::Le, "MIR", "LOT_ID"), ["NEW"]);
    std::fs::remove_file(&output).unwrap();
    for bad in [&["mir.lot_id=NEW"][..], &[], &["sdr.hand_id=1", "-o", output.to_str().unwrap()]] {
        assert_eq!(run(bad).status.code(), Some(2), "{bad:?}");
        assert!(!output.exists());
    }
    // The repair command has no option that sets values.
    for old in [["--set", "mir.lot_id=NEW"], ["--wafer", "W1"]] {
        let o = std::process::Command::new(env!("CARGO_BIN_EXE_stdf-tools")).arg(&input).args(old).output().unwrap();
        assert!(o.status.code() == Some(2) && String::from_utf8_lossy(&o.stderr).contains("stdf-tools set"), "{old:?}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn set_command_and_pipes() {
    use std::io::Write;
    use std::process::{Command, Output, Stdio};
    let run = |args: &[&str], input: &[u8]| -> Output {
        let mut child = Command::new(env!("CARGO_BIN_EXE_stdf-tools")).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        // A refused command line may exit before reading.
        let _ = child.stdin.take().unwrap().write_all(input);
        child.wait_with_output().unwrap()
    };
    let lot = |data: &[u8], format| get(data, format, Order::Le, "MIR", "LOT_ID");
    // A file a repair would change: its MRR is gone.
    let mut recs = common::valid_records(E::Le);
    recs.pop();
    let damaged = recs.concat();

    let set = run(&["set", "mir.lot_id=NEW", "Mir.job_nam=a=b", "-", "-o", "-"], &damaged);
    assert_eq!(set.status.code(), Some(0), "{}", String::from_utf8_lossy(&set.stderr));
    assert_eq!(lot(&set.stdout, Format::Stdf), ["NEW"]);
    assert!(get(&set.stdout, Format::Stdf, Order::Le, "MRR", "FINISH_T").is_empty(), "set does not repair");

    // Stdout holds only the file, so it can feed the next command.
    let repaired = run(&["repair", "-", "--to", "atdf", "-o", "-"], &damaged);
    assert_eq!(repaired.status.code(), Some(1));
    assert!(repaired.stdout.starts_with(b"FAR:"));
    let both = run(&["set", "mir.lot_id=NEW", "-", "-o", "-"], &repaired.stdout);
    assert_eq!(lot(&both.stdout, Format::Atdf), ["NEW"]);
    let read = run(&["inspect", "-", "--json"], &both.stdout);
    assert!(String::from_utf8_lossy(&read.stdout).contains("NEW"));

    for bad in [&["set", "-", "-o", "-"][..], &["set", "mir.lot_id=N", "-"], &["set", "mir.lot_id=N", "-", "-o", "-", "--to", "atdf"], &["set", "mir.lot_id=N", "a", "b", "-o", "-"], &["set", "sdr.hand_id=1", "-", "-o", "-"]] {
        let o = run(bad, &damaged);
        assert_eq!(o.status.code(), Some(2), "{bad:?}");
        assert!(o.stdout.is_empty(), "{bad:?}");
    }
}
