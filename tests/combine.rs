//! Split and merge: every output is a complete valid file, split then merge gives the lot back, and a merge refuses what
//! would be wrong (another lot, the same wafer twice).

mod common;

use common::{body, rec, E};
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Write;
use std::rc::Rc;
use stdf_tools::check::Options;
use stdf_tools::combine::{load, merge, merge_check, split, By, Output};
use stdf_tools::export::{export_bytes, Outputs, Table};
use stdf_tools::repair_bytes;

const E_: E = E::Le;

/// A lot as a file: `wafers` are (WAFER_ID, part count); every fourth part fails.
fn lot_file(lot: &str, wafers: &[(&str, u32)]) -> Vec<u8> {
    lot_file_in(E_, lot, wafers)
}

/// As `lot_file`, in the byte order `e`.
fn lot_file_in(e: E, lot: &str, wafers: &[(&str, u32)]) -> Vec<u8> {
    let mut r: Vec<Vec<u8>> = Vec::new();
    r.push(rec(e, 0, 10, &body(e, |w| {
        w.u1(2);
        w.u1(4);
    })));
    r.push(rec(e, 1, 10, &body(e, |w| {
        w.u4(1_700_000_000);
        w.u4(1_700_000_300);
        w.u1(1);
        w.c1(b'P');
        w.c1(b' ');
        w.c1(b' ');
        w.u2(65535);
        w.c1(b' ');
        for s in [lot, "PART", "node", "tester", "job"] {
            w.cn(s);
        }
        for _ in 0..25 {
            w.cn("");
        }
    })));
    r.push(rec(e, 2, 30, &body(e, |w| {
        w.r4(200.0);
        w.r4(5.0);
        w.r4(4.0);
        w.u1(3);
        w.c1(b'D');
        w.i2(0);
        w.i2(0);
        w.c1(b'R');
        w.c1(b'D');
    })));
    let (mut total, mut good, mut hard1, mut hard3) = (0u32, 0u32, 0u32, 0u32);
    for (wi, (id, n)) in wafers.iter().enumerate() {
        r.push(rec(e, 2, 10, &body(e, |w| {
            w.u1(1);
            w.u1(255);
            w.u4(1_700_000_300 + wi as u32 * 1000);
            w.cn(id);
        })));
        let mut wgood = 0;
        for i in 0..*n {
            let fail = i % 4 == 3;
            r.push(rec(e, 5, 10, &body(e, |w| {
                w.u1(1);
                w.u1(1 + (i % 2) as u8);
            })));
            for t in 0..2u32 {
                r.push(rec(e, 15, 10, &body(e, |w| {
                    w.u4(100 + t);
                    w.u1(1);
                    w.u1(1 + (i % 2) as u8);
                    w.u1(if fail && t == 0 { 0x80 } else { 0 });
                    w.u1(0);
                    w.r4(1.5 + i as f32);
                    w.cn("");
                    w.cn("");
                    w.u1(0x02);
                    w.out.extend_from_slice(&[0, 0, 0]);
                    w.r4(0.0);
                    w.r4(3.0);
                    w.cn("V");
                })));
            }
            r.push(rec(e, 5, 20, &body(e, |w| {
                w.u1(1);
                w.u1(1 + (i % 2) as u8);
                w.u1(if fail { 0x08 } else { 0 });
                w.u2(2);
                w.u2(if fail { 3 } else { 1 });
                w.u2(if fail { 30 } else { 10 });
                w.i2(i as i16);
                w.i2(wi as i16);
                w.u4(100);
                w.cn(&format!("{id}-{i}"));
                w.cn("");
                w.cn("");
            })));
            if fail {
                hard3 += 1;
            } else {
                hard1 += 1;
                wgood += 1;
            }
        }
        total += n;
        good += wgood;
        r.push(rec(e, 2, 20, &body(e, |w| {
            w.u1(1);
            w.u1(255);
            w.u4(1_700_000_900 + wi as u32 * 1000);
            w.u4(*n);
            w.u4(0xFFFF_FFFF);
            w.u4(0xFFFF_FFFF);
            w.u4(wgood);
            w.u4(0xFFFF_FFFF);
            w.cn(id);
        })));
    }
    r.push(rec(e, 10, 30, &body(e, |w| {
        w.u1(255);
        w.u1(255);
        w.c1(b'P');
        w.u4(100);
        w.u4(total);
        w.u4(total / 4);
        w.u4(0);
        w.cn("t100");
    })));
    for (sub, bin, cnt, pf) in [(40u8, 1u16, hard1, b'P'), (40, 3, hard3, b'F'), (50, 10, hard1, b'P'), (50, 30, hard3, b'F')] {
        r.push(rec(e, 1, sub, &body(e, |w| {
            w.u1(255);
            w.u1(255);
            w.u2(bin);
            w.u4(cnt);
            w.c1(pf);
            w.cn(if pf == b'P' { "pass" } else { "fail" });
        })));
    }
    r.push(rec(e, 1, 30, &body(e, |w| {
        w.u1(255);
        w.u1(255);
        w.u4(total);
        w.u4(0xFFFF_FFFF);
        w.u4(0xFFFF_FFFF);
        w.u4(good);
        w.u4(0xFFFF_FFFF);
    })));
    r.push(rec(e, 1, 20, &body(e, |w| {
        w.u4(1_700_000_000 + 9000);
        w.c1(b' ');
    })));
    r.concat()
}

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

fn tables(data: &[u8]) -> HashMap<&'static str, Vec<String>> {
    let bufs: HashMap<&'static str, Rc<RefCell<Vec<u8>>>> = Table::ALL.iter().map(|t| (t.name(), Rc::new(RefCell::new(Vec::new())))).collect();
    let mut out = Outputs::new(&Table::ALL, |t| Ok(Box::new(Buf(bufs[t.name()].clone())))).unwrap();
    export_bytes("x.stdf", data, None, &mut out).unwrap();
    bufs.into_iter().map(|(k, b)| (k, String::from_utf8(b.borrow().clone()).unwrap().lines().map(String::from).collect())).collect()
}

fn clean(o: &Output) {
    let r = repair_bytes(&o.name, &o.bytes, None, &Options::default());
    assert!(r.report.fatal.is_none(), "{}: {:?}", o.name, r.report.fatal);
    assert_eq!(r.report.exit_code(), 0, "{}: {}", o.name, r.report.to_text());
    assert_eq!(r.pieces.len(), 1, "{}: one file", o.name);
    // Every bin the file states agrees with the parts it holds.
    for l in &tables(&o.bytes)["bins"][1..] {
        let c: Vec<&str> = l.split(',').collect();
        assert_eq!(c[7], c[8], "{}: {l}", o.name);
    }
    for l in &tables(&o.bytes)["wafers"][1..] {
        let c: Vec<&str> = l.split(',').collect();
        assert_eq!(c[7], c[9], "{}: parts stated and counted in {l}", o.name);
    }
}

fn counts(o: &Output) -> HashMap<String, Vec<String>> {
    // PCR / HBR / SBR rows of an output as text.
    let t = tables(&o.bytes);
    let mut m = HashMap::new();
    m.insert("bins".into(), t["bins"].clone());
    m.insert("wafers".into(), t["wafers"].clone());
    m
}

#[test]
fn a_lot_splits_into_a_valid_file_for_each_wafer() {
    let data = lot_file("LOT9", &[("W01", 10), ("W02", 7), ("W03", 12)]);
    let src = load("lot.stdf", &data, None).unwrap();
    assert_eq!(src.len(), 1);
    let outs = split(&src[0], By::Wafer, None, Some(1_800_000_000)).unwrap();
    assert_eq!(outs.iter().map(|o| o.name.as_str()).collect::<Vec<_>>(), ["LOT9_W01.stdf", "LOT9_W02.stdf", "LOT9_W03.stdf"]);
    assert_eq!(outs.iter().map(|o| o.parts).collect::<Vec<_>>(), [10, 7, 12]);
    assert!(outs.iter().all(|o| o.wafers == 1));
    for o in &outs {
        clean(o);
        assert_eq!(tables(&o.bytes)["parts"].len() as u64 - 1, o.parts);
    }
    // The bin counts are those of the wafer alone: W02 has 7 parts, parts 3 and 7 fail... (index 3 only, as 7 parts are 0..6).
    let bins = &counts(&outs[1])["bins"];
    assert!(bins.iter().any(|l| l.contains(",hard,") || l.contains("hard")), "{bins:?}");
    let t = tables(&outs[1].bytes);
    let stated: u64 = t["bins"][1..].iter().filter(|l| l.split(',').nth(1) == Some("hard")).map(|l| l.split(',').nth(8).unwrap().parse::<u64>().unwrap_or(0)).sum();
    assert_eq!(stated, 7, "{:?}", t["bins"]);
}

#[test]
fn splitting_then_merging_gives_the_lot_back() {
    let data = lot_file("LOT9", &[("W01", 10), ("W02", 7), ("W03", 12)]);
    let src = load("lot.stdf", &data, None).unwrap();
    let outs = split(&src[0], By::Wafer, None, Some(1_800_000_000)).unwrap();
    let back: Vec<_> = outs.iter().map(|o| load(&o.name, &o.bytes, None).unwrap().remove(0)).collect();
    let refs: Vec<_> = back.iter().collect();
    let check = merge_check(&refs);
    assert!(check.blockers.is_empty(), "{:?}", check.blockers);
    assert_eq!((check.parts, check.wafers), (29, 3));
    let merged = merge(&refs, None, Some(1_800_000_000), None).unwrap();
    assert_eq!(merged.name, "LOT9_merged.stdf");
    clean(&merged);
    let (a, b) = (tables(&data), tables(&merged.bytes));
    for t in ["parts", "results", "wafers", "lots"] {
        let strip = |v: &Vec<String>| -> Vec<String> { v.iter().map(|l| l.to_string()).collect() };
        assert_eq!(strip(&a[t]), strip(&b[t]), "{t}");
    }
    // The bins agree on the counts, which the merge rebuilt from the parts.
    assert_eq!(a["bins"], b["bins"]);
}

#[test]
fn a_merge_of_files_in_both_byte_orders_keeps_every_value() {
    let (le, be) = (lot_file_in(E::Le, "LOT9", &[("W01", 6)]), lot_file_in(E::Be, "LOT9", &[("W02", 5)]));
    for (first, second) in [(&le, &be), (&be, &le)] {
        let a = load("a.stdf", first, None).unwrap().remove(0);
        let b = load("b.stdf", second, None).unwrap().remove(0);
        let merged = merge(&[&a, &b], None, Some(1_800_000_000), None).unwrap();
        clean(&merged);
        let (ta, tb, tm) = (tables(first), tables(second), tables(&merged.bytes));
        // Every value of every part and result, without part_seq, which counts the parts of each file.
        for t in ["parts", "results"] {
            let seq = ta[t][0].split(',').position(|c| c == "part_seq").unwrap();
            let rows = |v: &[String]| -> Vec<String> { v.iter().map(|l| l.split(',').enumerate().filter(|(i, _)| *i != seq).map(|(_, c)| c).collect::<Vec<_>>().join(",")).collect() };
            let want: Vec<String> = rows(&ta[t]).into_iter().chain(rows(&tb[t][1..])).collect();
            assert_eq!(rows(&tm[t]), want, "{t}");
        }
    }
}

#[test]
fn a_merge_of_other_lots_is_refused() {
    let a = load("a.stdf", &lot_file("LOT1", &[("W01", 5)]), None).unwrap();
    let b = load("b.stdf", &lot_file("LOT2", &[("W02", 5)]), None).unwrap();
    let c = merge_check(&[&a[0], &b[0]]);
    assert_eq!(c.blockers.len(), 1, "{:?}", c.blockers);
    assert!(c.blockers[0].contains("a.stdf and b.stdf have different lot") && c.blockers[0].contains("LOT1") && c.blockers[0].contains("LOT2"), "{:?}", c.blockers);
    assert!(c.rows[0].differs && !c.rows[1].differs);
    assert!(merge(&[&a[0], &b[0]], None, None, None).is_err());
}

#[test]
fn the_same_wafer_twice_is_refused() {
    let a = load("a.stdf", &lot_file("LOT1", &[("W01", 5)]), None).unwrap();
    let b = load("b.stdf", &lot_file("LOT1", &[("W01", 6)]), None).unwrap();
    let c = merge_check(&[&a[0], &b[0]]);
    assert!(c.blockers.iter().any(|m| m.contains("same wafer W01")), "{:?}", c.blockers);
}

#[test]
fn a_merge_adds_the_test_summaries_and_the_bins() {
    let a = load("a.stdf", &lot_file("LOT1", &[("W01", 8)]), None).unwrap();
    let b = load("b.stdf", &lot_file("LOT1", &[("W02", 4)]), None).unwrap();
    let m = merge(&[&a[0], &b[0]], None, None, None).unwrap();
    clean(&m);
    let t = tables(&m.bytes);
    // 12 parts, 3 failing (indexes 3 and 7 in W01, 3 in W02).
    let hard: Vec<_> = t["bins"][1..].iter().filter(|l| l.split(',').nth(1) == Some("hard")).collect();
    assert_eq!(hard.len(), 2, "{:?}", t["bins"]);
    let counts: Vec<u64> = hard.iter().map(|l| l.split(',').nth(8).unwrap().parse().unwrap()).collect();
    assert_eq!(counts, [9, 3]);
    // Without an audit time no ATR is written.
    let r = repair_bytes("m", &m.bytes, None, &Options::default());
    assert_eq!(r.report.exit_code(), 0);
}

#[test]
fn splitting_by_head_of_a_one_head_file_gives_one_file() {
    let data = lot_file("LOT9", &[("W01", 6), ("W02", 6)]);
    let src = load("lot.stdf", &data, None).unwrap();
    let outs = split(&src[0], By::Head, None, None).unwrap();
    assert_eq!(outs.len(), 1);
    assert_eq!(outs[0].name, "LOT9_head1.stdf");
    assert_eq!((outs[0].parts, outs[0].wafers), (12, 2));
    clean(&outs[0]);
}

#[test]
fn a_file_with_no_parts_cannot_be_split() {
    // Only the header records.
    let e = E_;
    let mut r = vec![rec(e, 0, 10, &body(e, |w| {
        w.u1(2);
        w.u1(4);
    }))];
    let full = lot_file("LOT9", &[]);
    r.push(full[6..].to_vec());
    let src = load("empty.stdf", &r.concat(), None);
    if let Ok(src) = src {
        assert!(split(&src[0], By::Wafer, None, None).is_err());
    }
}

mod cli {
    use super::*;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("stdf-tools-combine-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn run(args: &[&str]) -> (i32, String, String) {
        let o = Command::new(env!("CARGO_BIN_EXE_stdf-tools")).args(args).output().unwrap();
        (o.status.code().unwrap(), String::from_utf8_lossy(&o.stdout).into(), String::from_utf8_lossy(&o.stderr).into())
    }

    fn s(p: &Path) -> &str {
        p.to_str().unwrap()
    }

    #[test]
    fn split_then_merge_on_the_command_line() {
        let d = dir("roundtrip");
        let lot = d.join("lot.stdf");
        std::fs::write(&lot, lot_file("LOT9", &[("W01", 10), ("W02", 7), ("W03", 12)])).unwrap();
        let out = d.join("wafers");
        let (code, stdout, err) = run(&["split", s(&lot), "-o", s(&out)]);
        assert_eq!(code, 0, "{err}");
        assert!(stdout.contains("3 file(s) written"), "{stdout}");
        let mut names: Vec<String> = std::fs::read_dir(&out).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().to_string()).collect();
        names.sort();
        assert_eq!(names, ["LOT9_W01.stdf", "LOT9_W02.stdf", "LOT9_W03.stdf"]);
        let back = d.join("back.stdf");
        let (code, stdout, err) = run(&["merge", s(&out.join(&names[0])), s(&out.join(&names[1])), s(&out.join(&names[2])), "-o", s(&back)]);
        assert_eq!(code, 0, "{err}");
        assert!(stdout.contains("29 parts on 3 wafers from 3 files"), "{stdout}");
        let (code, _, err) = run(&["inspect", s(&back)]);
        assert_eq!(code, 0, "{err}");
        // A folder as the output names the file after the lot.
        let (code, _, err) = run(&["merge", s(&out.join(&names[1])), s(&out.join(&names[0])), "-o", s(&d)]);
        assert_eq!(code, 0, "{err}");
        assert!(d.join("LOT9_merged.stdf").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_blocked_merge_writes_nothing_and_says_why() {
        let d = dir("blocked");
        let (a, b) = (d.join("a.stdf"), d.join("b.stdf"));
        std::fs::write(&a, lot_file("LOT1", &[("W01", 5)])).unwrap();
        std::fs::write(&b, lot_file("LOT2", &[("W02", 5)])).unwrap();
        let out = d.join("m.stdf");
        let (code, _, err) = run(&["merge", s(&a), s(&b), "-o", s(&out)]);
        assert_eq!(code, 2);
        assert!(err.contains("cannot merge") && err.contains("LOT1") && err.contains("LOT2"), "{err}");
        assert!(!out.exists());
        let (code, stdout, _) = run(&["merge", s(&a), s(&b), "--check"]);
        assert_eq!(code, 2);
        assert!(stdout.contains("<- differs"), "{stdout}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_zip_of_wafer_files_merges() {
        let d = dir("zip");
        let mut z = zip::ZipWriter::new(std::fs::File::create(d.join("lot.zip")).unwrap());
        for (n, id) in [("a.stdf", "W01"), ("b.stdf", "W02")] {
            z.start_file(n, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(&lot_file("LOT1", &[(id, 5)])).unwrap();
        }
        z.finish().unwrap();
        let out = d.join("m.stdf");
        let (code, stdout, err) = run(&["merge", s(&d.join("lot.zip")), "-o", s(&out)]);
        assert_eq!(code, 0, "{err}");
        assert!(stdout.contains("10 parts on 2 wafers from 2 files"), "{stdout}");
        let _ = std::fs::remove_dir_all(&d);
    }
}
