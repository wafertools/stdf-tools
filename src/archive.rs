//! Zip archives of test files: every STDF or ATDF file inside is its own input, as tsmap loads a zip as a batch.
//!
//! Folders are ignored and only the file name is used. Entries that are themselves `.gz` or `.bz2` are kept as they are,
//! because `decompress` unwraps them by content. Other files (CSV, text, macOS `__MACOSX` copies) are left out and counted.

use std::io::Read;
use std::path::PathBuf;

/// Names tsmap loads from a zip that are STDF or ATDF (before any `.gz` / `.bz2` suffix).
const WANTED: [&str; 4] = ["stdf", "std", "atdf", "atd"];

/// True when `data` begins like a zip archive (a local file header, or the end record of an empty one).
pub fn is_zip(data: &[u8]) -> bool {
    data.starts_with(b"PK\x03\x04") || data.starts_with(b"PK\x05\x06")
}

/// The file name to use for the archive entry `path`, or `None` when it is not an STDF or ATDF file.
pub fn wanted(path: &str) -> Option<String> {
    if path.ends_with('/') || path.split(['/', '\\']).any(|p| p == "__MACOSX") {
        return None;
    }
    let name = path.rsplit(['/', '\\']).next()?;
    if name.is_empty() || name.starts_with("._") {
        return None;
    }
    let lower = name.to_ascii_lowercase();
    let core = lower.strip_suffix(".gz").or_else(|| lower.strip_suffix(".bz2")).unwrap_or(&lower);
    let ext = core.rsplit_once('.')?.1;
    WANTED.contains(&ext).then(|| name.to_string())
}

/// Gives names that differ: a second `a.stdf` becomes `folder_a.stdf` (from its path in the archive), then `a_2.stdf`.
fn unique(entries: Vec<(usize, String, String)>) -> Vec<(usize, String)> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for (i, path, name) in entries {
        let mut n = name.clone();
        if seen.contains(&n) {
            n = path.replace(['/', '\\'], "_");
        }
        let mut k = 2;
        while seen.contains(&n) {
            n = match name.rsplit_once('.') {
                Some((s, e)) => format!("{s}_{k}.{e}"),
                None => format!("{name}_{k}"),
            };
            k += 1;
        }
        seen.insert(n.clone());
        out.push((i, n));
    }
    out
}

/// What was found in one archive: the entries to read as (index, name), and how many files were left out.
pub struct Listing {
    pub entries: Vec<(usize, String)>,
    pub skipped: usize,
}

fn list<R: Read + std::io::Seek>(zip: &mut zip::ZipArchive<R>) -> Result<Listing, String> {
    let mut found = Vec::new();
    let mut skipped = 0;
    for i in 0..zip.len() {
        let f = zip.by_index_raw(i).map_err(|e| format!("zip: {e}"))?;
        if f.is_dir() {
            continue;
        }
        let path = f.name().map_err(|e| format!("zip: {e}"))?.to_string();
        match wanted(&path) {
            Some(name) => found.push((i, path, name)),
            None => skipped += 1,
        }
    }
    Ok(Listing { entries: unique(found), skipped })
}

fn read_entry<R: Read + std::io::Seek>(zip: &mut zip::ZipArchive<R>, i: usize) -> Result<Vec<u8>, String> {
    let mut f = zip.by_index(i).map_err(|e| format!("zip: {e}"))?;
    let mut out = Vec::new();
    // A damaged size field must not reserve gigabytes: grow as it is read.
    let _ = out.try_reserve_exact((f.size() as usize).min(1 << 28));
    f.read_to_end(&mut out).map_err(|e| format!("zip: {e}"))?;
    Ok(out)
}

/// The files found in an archive held in memory, and how many others were left out.
pub type Expanded = (Vec<(String, Vec<u8>)>, usize);

pub fn expand_bytes(data: &[u8]) -> Result<Expanded, String> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(data)).map_err(|e| format!("zip: {e}"))?;
    let l = list(&mut zip)?;
    let mut out = Vec::new();
    for (i, name) in l.entries {
        let bytes = read_entry(&mut zip, i).map_err(|e| format!("{name}: {e}"))?;
        out.push((name, bytes));
    }
    Ok((out, l.skipped))
}

/// One input of a command: a file, or one file inside a zip archive. Read it with `read` when it is needed.
#[derive(Clone, Debug)]
pub struct Source {
    /// What to call it in messages: the path, or `archive.zip/entry`.
    pub label: String,
    /// The file name to build output names from.
    pub name: String,
    path: PathBuf,
    entry: Option<usize>,
}

impl Source {
    fn is_stdin(&self) -> bool {
        self.path.as_os_str() == "-"
    }

    pub fn read(&self) -> Result<Vec<u8>, String> {
        match self.entry {
            None if self.is_stdin() => {
                let mut data = Vec::new();
                std::io::stdin().lock().read_to_end(&mut data).map_err(|e| format!("cannot read: {e}"))?;
                if is_zip(&data) {
                    return Err("a zip archive cannot be read from stdin; give its path".into());
                }
                Ok(data)
            }
            None => std::fs::read(&self.path).map_err(|e| format!("cannot read: {e}")),
            Some(i) => {
                let f = std::fs::File::open(&self.path).map_err(|e| format!("cannot read: {e}"))?;
                let mut zip = zip::ZipArchive::new(std::io::BufReader::new(f)).map_err(|e| format!("zip: {e}"))?;
                read_entry(&mut zip, i)
            }
        }
    }
}

/// The inputs behind the command-line `paths`: each file as it is, and each zip archive as the files it holds.
/// A path that cannot be opened is still returned (reading it reports the error). Notes (an empty archive, files left out)
/// go in the second list.
pub fn sources(paths: &[PathBuf]) -> (Vec<Source>, Vec<String>) {
    let (mut out, mut notes) = (Vec::new(), Vec::new());
    for p in paths {
        // "-" is stdin; a file of that name is given as "./-".
        if p.as_os_str() == "-" {
            out.push(Source { label: "stdin".into(), name: "stdin".into(), path: p.clone(), entry: None });
            continue;
        }
        let label = p.display().to_string();
        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| label.clone());
        let plain = Source { label: label.clone(), name, path: p.clone(), entry: None };
        let mut head = [0u8; 4];
        let zipped = std::fs::File::open(p).and_then(|mut f| f.read(&mut head).map(|n| is_zip(&head[..n]))).unwrap_or(false);
        if !zipped {
            out.push(plain);
            continue;
        }
        let listed = std::fs::File::open(p)
            .map_err(|e| e.to_string())
            .and_then(|f| zip::ZipArchive::new(std::io::BufReader::new(f)).map_err(|e| format!("zip: {e}")))
            .and_then(|mut z| list(&mut z));
        match listed {
            Err(e) => {
                notes.push(format!("{label}: cannot read the archive: {e}"));
                out.push(plain);
            }
            Ok(l) => {
                if l.entries.is_empty() {
                    notes.push(format!("{label}: no STDF or ATDF files in the archive"));
                }
                if l.skipped > 0 && !l.entries.is_empty() {
                    notes.push(format!("{label}: {} other file(s) in the archive left out", l.skipped));
                }
                for (i, name) in l.entries {
                    out.push(Source { label: format!("{label}/{name}"), name, path: p.clone(), entry: Some(i) });
                }
            }
        }
    }
    (out, notes)
}

/// `name` without a compression suffix, for naming what is written.
pub fn plain_name(name: &str) -> String {
    let mut n = name.to_string();
    for ext in [".gz", ".bz2"] {
        if let Some(s) = n.strip_suffix(ext) {
            n = s.to_string();
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_test_files_are_wanted() {
        assert_eq!(wanted("lot/W01.stdf").as_deref(), Some("W01.stdf"));
        assert_eq!(wanted("W02.STD.gz").as_deref(), Some("W02.STD.gz"));
        assert_eq!(wanted("a\\b.atdf.bz2").as_deref(), Some("b.atdf.bz2"));
        assert_eq!(wanted("notes.csv"), None);
        assert_eq!(wanted("lot/"), None);
        assert_eq!(wanted("__MACOSX/lot/._W01.stdf"), None);
        assert_eq!(wanted("._W01.stdf"), None);
        assert_eq!(wanted("README"), None);
    }

    #[test]
    fn repeated_names_are_told_apart() {
        let u = unique(vec![(0, "a/x.stdf".into(), "x.stdf".into()), (1, "b/x.stdf".into(), "x.stdf".into()), (2, "b/x.stdf".into(), "x.stdf".into())]);
        let names: Vec<_> = u.iter().map(|(_, n)| n.as_str()).collect();
        assert_eq!(names, ["x.stdf", "b_x.stdf", "x_2.stdf"]);
    }
}
