//! The CSV tables: row counts agree with the summary, values the repair wrote are marked, ATDF and STDF twins give the same
//! tables, and joined files keep their file number.

mod common;

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::rc::Rc;
use stdf_tools::check::Options;
use stdf_tools::export::{export_bytes, Outputs, Table};
use stdf_tools::summary::summarise_bytes;
use stdf_tools::{decompress, repair_bytes, Format};

struct Buf(Rc<RefCell<Vec<u8>>>);
impl Write for Buf {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn input(name: &str) -> Vec<u8> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/input").join(name);
    decompress(std::fs::read(p).unwrap()).unwrap()
}

/// The tables of a file as rows of cells.
fn tables(name: &str) -> (HashMap<&'static str, Vec<Vec<String>>>, stdf_tools::export::Exported) {
    let data = input(name);
    let bufs: HashMap<&'static str, Rc<RefCell<Vec<u8>>>> = Table::ALL.iter().map(|t| (t.name(), Rc::new(RefCell::new(Vec::new())))).collect();
    let mut out = Outputs::new(&Table::ALL, |t| Ok(Box::new(Buf(bufs[t.name()].clone())))).unwrap();
    let done = export_bytes(name, &data, None, &mut out).unwrap();
    let parsed = bufs
        .into_iter()
        .map(|(k, b)| {
            let text = String::from_utf8(b.borrow().clone()).unwrap();
            (k, text.lines().map(|l| l.split(',').map(String::from).collect()).collect::<Vec<Vec<String>>>())
        })
        .collect();
    (parsed, done)
}

fn column(t: &Table, rows: &[Vec<String>], name: &str) -> usize {
    assert_eq!(rows[0], t.columns(), "{}: header", t.name());
    t.columns().iter().position(|c| *c == name).unwrap()
}

#[test]
fn every_readable_example_has_the_rows_the_summary_counts() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/input");
    for e in std::fs::read_dir(dir).unwrap() {
        let name = e.unwrap().file_name().to_string_lossy().to_string();
        let data = input(&name);
        let s = summarise_bytes(&name, &data, None, None);
        if s.fatal.is_some() {
            continue;
        }
        let (t, done) = tables(&name);
        assert_eq!(done.files, s.files.len(), "{name}: files");
        let parts: u64 = s.files.iter().map(|f| f.parts).sum();
        // The summary reads the input as it is; the export reads the repaired file, which can add a closing PRR.
        let rows = t["parts"].len() as u64 - 1;
        assert!(rows >= parts, "{name}: {rows} part rows for {parts} parts");
        assert_eq!(t["lots"].len() - 1, s.files.len(), "{name}: lots");
        for tb in Table::ALL {
            assert_eq!(t[tb.name()][0], tb.columns(), "{name} {}: header", tb.name());
            assert!(t[tb.name()].iter().all(|r| r.len() == tb.columns().len()), "{name} {}: ragged row", tb.name());
        }
    }
}

#[test]
fn a_clean_file_has_nothing_written_by_the_tool() {
    let (t, done) = tables("valid.stdf");
    assert_eq!(done.exit_code, 0);
    for tb in Table::ALL {
        let c = column(&tb, &t[tb.name()], "written_by_tool");
        assert!(t[tb.name()][1..].iter().all(|r| r[c] == "false"), "{}", tb.name());
    }
    assert_eq!(t["parts"].len() - 1, 2);
    assert_eq!(t["results"].len() - 1, 2);
    let c = column(&Table::Parts, &t["parts"], "part_seq");
    let seqs: Vec<_> = t["parts"][1..].iter().map(|r| r[c].clone()).collect();
    assert_eq!(seqs, ["1", "2"]);
    // Every result points at a part.
    let rc = column(&Table::Results, &t["results"], "part_seq");
    assert!(t["results"][1..].iter().all(|r| seqs.contains(&r[rc])));
}

#[test]
fn a_part_the_repair_closed_is_marked() {
    let (t, done) = tables("drop_PRR1.stdf");
    assert_eq!(done.exit_code, 1);
    let c = column(&Table::Parts, &t["parts"], "written_by_tool");
    assert!(t["parts"][1..].iter().any(|r| r[c] == "true"), "the part with the missing PRR is not marked");
    assert!(t["parts"][1..].iter().any(|r| r[c] == "false"), "a good part is marked");
}

#[test]
fn a_wafer_whose_record_was_made_or_corrected_is_marked() {
    for name in ["drop_WRR.stdf", "trunc_in_PRR.stdf"] {
        let (t, _) = tables(name);
        let c = column(&Table::Wafers, &t["wafers"], "written_by_tool");
        assert!(t["wafers"][1..].iter().any(|r| r[c] == "true"), "{name}: the wafer is not marked");
    }
}

#[test]
fn a_file_and_its_conversion_to_atdf_give_the_same_tables() {
    let data = input("valid.stdf");
    let atdf = repair_bytes("valid.stdf", &data, None, &Options { to: Some(Format::Atdf), ..Options::default() }).pieces.remove(0);
    let tables_of = |bytes: &[u8]| -> HashMap<&'static str, String> {
        let bufs: HashMap<&'static str, Rc<RefCell<Vec<u8>>>> = Table::ALL.iter().map(|t| (t.name(), Rc::new(RefCell::new(Vec::new())))).collect();
        let mut out = Outputs::new(&Table::ALL, |t| Ok(Box::new(Buf(bufs[t.name()].clone())))).unwrap();
        export_bytes("x", bytes, None, &mut out).unwrap();
        bufs.into_iter().map(|(k, b)| (k, String::from_utf8(b.borrow().clone()).unwrap())).collect()
    };
    let (a, b) = (tables_of(&data), tables_of(&atdf));
    for tb in Table::ALL {
        assert_eq!(a[tb.name()], b[tb.name()], "{}", tb.name());
    }
}

#[test]
fn joined_files_keep_their_file_number() {
    let (t, done) = tables("two_files_in_one.stdf");
    assert_eq!(done.files, 3);
    let c = column(&Table::Lots, &t["lots"], "file");
    let files: Vec<_> = t["lots"][1..].iter().map(|r| r[c].clone()).collect();
    assert_eq!(files, ["1", "2", "3"]);
}

#[test]
fn an_unreadable_file_writes_headers_and_reports_the_reason() {
    let bufs: Vec<Rc<RefCell<Vec<u8>>>> = Table::ALL.iter().map(|_| Rc::new(RefCell::new(Vec::new()))).collect();
    let mut out = Outputs::new(&Table::ALL, |t| Ok(Box::new(Buf(bufs[Table::ALL.iter().position(|&a| a == t).unwrap()].clone())))).unwrap();
    let done = export_bytes("x", b"abc", Some(Format::Stdf), &mut out).unwrap();
    assert!(done.fatal.is_some());
    assert_eq!(done.exit_code, 2);
    assert_eq!(done.rows, [0; 5]);
}

#[test]
fn only_the_chosen_tables_are_made() {
    let data = input("valid.stdf");
    let made = Rc::new(RefCell::new(Vec::new()));
    let mut out = Outputs::new(&[Table::Parts, Table::Bins], |t| {
        made.borrow_mut().push(t.name());
        Ok(Box::new(Buf(Rc::new(RefCell::new(Vec::new())))))
    })
    .unwrap();
    export_bytes("valid.stdf", &data, None, &mut out).unwrap();
    assert_eq!(*made.borrow(), ["parts", "bins"]);
    assert_eq!(out.rows(Table::Results), 0);
}

#[test]
fn a_multi_result_record_gives_a_row_for_each_value() {
    use common::{body, rec, valid_records, E};
    let e = E::Le;
    let mut recs = valid_records(e);
    // After the first part's PIR: an MPR with no return states and three results.
    let mpr = rec(e, 15, 15, &body(e, |w| {
        w.u4(500);
        w.u1(1);
        w.u1(1);
        w.u1(0);
        w.u1(0);
        w.u2(0);
        w.u2(3);
        for v in [1.5f32, 2.5, 3.5] {
            w.r4(v);
        }
        w.cn("multi");
        w.cn("");
    }));
    let first_pir = recs.iter().position(|r| r[2] == 5 && r[3] == 10).unwrap();
    recs.insert(first_pir + 1, mpr);
    let data: Vec<u8> = recs.concat();
    let bufs: HashMap<&'static str, Rc<RefCell<Vec<u8>>>> = Table::ALL.iter().map(|t| (t.name(), Rc::new(RefCell::new(Vec::new())))).collect();
    let mut out = Outputs::new(&Table::ALL, |t| Ok(Box::new(Buf(bufs[t.name()].clone())))).unwrap();
    export_bytes("mpr.stdf", &data, None, &mut out).unwrap();
    let text = String::from_utf8(bufs["results"].borrow().clone()).unwrap();
    let rows: Vec<Vec<&str>> = text.lines().skip(1).map(|l| l.split(',').collect()).collect();
    let mp: Vec<_> = rows.iter().filter(|r| r[5] == "MPR").collect();
    assert_eq!(mp.len(), 3, "{text}");
    assert_eq!(mp.iter().map(|r| r[8]).collect::<Vec<_>>(), ["0", "1", "2"]);
    assert_eq!(mp.iter().map(|r| r[9]).collect::<Vec<_>>(), ["1.5", "2.5", "3.5"]);
    assert!(mp.iter().all(|r| r[1] == "1" && r[4] == "500" && r[7] == "multi"));
    assert_eq!(rows.iter().filter(|r| r[5] == "PTR").count(), 8);
}

#[test]
fn result_usable_follows_the_flags_the_spec_names() {
    // A clean file's results are all usable.
    let (t, _) = tables("valid.stdf");
    let c = column(&Table::Results, &t["results"], "result_usable");
    assert!(t["results"][1..].iter().all(|r| r[c] == "true"));
    // A result whose value was not a number is marked invalid, and so is not usable; the value itself is not changed.
    let (t, _) = tables("nan_result.stdf");
    let c = column(&Table::Results, &t["results"], "result_usable");
    let f = column(&Table::Results, &t["results"], "test_flg");
    for r in &t["results"][1..] {
        let flg: u64 = r[f].parse().unwrap();
        assert_eq!(r[c] == "true", flg & 0x3F == 0, "{r:?}");
    }
    assert!(t["results"][1..].iter().any(|r| r[c] == "false"), "no unusable result found");
}
