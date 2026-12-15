//! Zip archives are read as a batch: each STDF or ATDF file inside is its own input to every command.

mod common;

use common::{valid_file, E};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use stdf_tools::archive::expand_bytes;

fn gzip(d: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    e.write_all(d).unwrap();
    e.finish().unwrap()
}

fn make_zip(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
    use zip::write::SimpleFileOptions;
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (i, (name, data)) in entries.iter().enumerate() {
        if name.ends_with('/') {
            z.add_directory(*name, SimpleFileOptions::default()).unwrap();
            continue;
        }
        let method = if i % 2 == 0 { zip::CompressionMethod::Deflated } else { zip::CompressionMethod::Stored };
        z.start_file(*name, SimpleFileOptions::default().compression_method(method)).unwrap();
        z.write_all(data).unwrap();
    }
    z.finish().unwrap().into_inner()
}

/// A lot as a zip: two STDF files (one inside a folder, one gzipped), and files that are not test data.
fn lot_zip() -> Vec<u8> {
    let stdf = valid_file(E::Le);
    make_zip(&[
        ("lot/", vec![]),
        ("lot/W01.stdf", stdf.clone()),
        ("W02.stdf.gz", gzip(&stdf)),
        ("notes.csv", b"a,b\n1,2\n".to_vec()),
        ("__MACOSX/lot/._W01.stdf", vec![0; 8]),
    ])
}

struct Dir(PathBuf);
impl Dir {
    fn new(tag: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("stdf-tools-archive-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_stdf-tools")).args(args).output().unwrap();
    (o.status.code().unwrap(), String::from_utf8_lossy(&o.stdout).into(), String::from_utf8_lossy(&o.stderr).into())
}

#[test]
fn the_files_in_an_archive_are_found_and_the_rest_counted() {
    let (files, skipped) = expand_bytes(&lot_zip()).unwrap();
    let names: Vec<_> = files.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["W01.stdf", "W02.stdf.gz"]);
    assert_eq!(skipped, 2);
    assert_eq!(files[0].1, valid_file(E::Le));
}

#[test]
fn a_file_that_is_not_an_archive_is_an_error() {
    assert!(expand_bytes(b"PK\x03\x04 not really").is_err());
}

#[test]
fn inspect_reads_each_file_in_the_archive() {
    let d = Dir::new("inspect");
    let z = d.path().join("lot.zip");
    std::fs::write(&z, lot_zip()).unwrap();
    let (code, out, err) = run(&["inspect", "--json", z.to_str().unwrap()]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(out.lines().filter(|l| l.starts_with('{')).count(), 2, "{out}");
    assert!(out.contains("lot.zip/W01.stdf") && out.contains("lot.zip/W02.stdf.gz"), "{out}");
    assert!(err.contains("2 other file(s) in the archive left out"), "{err}");
}

#[test]
fn repair_writes_each_file_in_the_archive_decompressed() {
    let d = Dir::new("repair");
    let z = d.path().join("lot.zip");
    std::fs::write(&z, lot_zip()).unwrap();
    let out = d.path().join("out");
    let (code, _, err) = run(&[z.to_str().unwrap(), "-o", out.to_str().unwrap(), "-q"]);
    assert_eq!(code, 0, "{err}");
    let mut names: Vec<_> = std::fs::read_dir(&out).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().to_string()).collect();
    names.sort();
    assert_eq!(names, ["W01.stdf", "W02.stdf"]);
    assert_eq!(std::fs::read(out.join("W01.stdf")).unwrap(), std::fs::read(out.join("W02.stdf")).unwrap());
}

#[test]
fn export_makes_tables_for_each_file_in_the_archive() {
    let d = Dir::new("export");
    let z = d.path().join("lot.zip");
    std::fs::write(&z, lot_zip()).unwrap();
    let out = d.path().join("tables");
    let (code, stdout, err) = run(&["export", z.to_str().unwrap(), "-o", out.to_str().unwrap(), "--tables", "parts"]);
    assert_eq!(code, 0, "{err}");
    assert!(stdout.contains("lot.zip/W01.stdf") && stdout.contains("lot.zip/W02.stdf.gz"), "{stdout}");
    for n in ["W01.parts.csv", "W02.parts.csv"] {
        assert_eq!(std::fs::read_to_string(out.join(n)).unwrap().lines().count(), 5, "{n}");
    }
}

#[test]
fn an_archive_with_no_test_files_says_so() {
    let d = Dir::new("empty");
    let z = d.path().join("none.zip");
    std::fs::write(&z, make_zip(&[("a.csv", b"x".to_vec())])).unwrap();
    let (code, _, err) = run(&["inspect", z.to_str().unwrap()]);
    assert!(err.contains("no STDF or ATDF files in the archive"), "{err}");
    assert_ne!(code, 0);
}
