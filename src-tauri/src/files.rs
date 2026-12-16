//! Choosing files: what a dropped folder holds, which types the dialogs offer, and where they open.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// How far down a dropped folder is searched, and how many files are taken from one drop. A person can drop a home
/// folder or a network share, so both are bounded, and the page is told when a limit was reached.
const MAX_DEPTH: usize = 3;
const MAX_FILES: usize = 500;

/// The files a drop stands for: files as they are, and the test files and zips inside folders. The second value says
/// what the person should know about it, if anything.
pub fn expand(dropped: &[PathBuf]) -> (Vec<PathBuf>, Option<String>) {
    let mut out = Vec::new();
    let (mut folders, mut cut) = (0, false);
    for p in dropped {
        if p.is_dir() {
            folders += 1;
            walk(p, 1, &mut out, &mut cut);
        } else {
            out.push(p.clone());
        }
    }
    let note = if cut {
        Some(format!("The folder holds more than was added: at most {MAX_FILES} files, from folders up to {MAX_DEPTH} deep."))
    } else if folders > 0 && out.is_empty() {
        Some("No STDF, ATDF or zip files in that folder.".into())
    } else {
        None
    };
    (out, note)
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>, cut: &mut bool) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        // `file_type` does not follow links, so a link back up the tree cannot loop.
        let Ok(kind) = e.file_type() else { continue };
        let name = e.file_name().to_string_lossy().into_owned();
        if kind.is_dir() {
            if depth < MAX_DEPTH {
                walk(&e.path(), depth + 1, out, cut);
            } else {
                *cut = true;
            }
        } else if kind.is_file() && (stdf_tools::archive::wanted(&name).is_some() || name.to_ascii_lowercase().ends_with(".zip")) {
            if out.len() < MAX_FILES {
                out.push(e.path());
            } else {
                *cut = true;
            }
        }
    }
}

/// The extensions for a dialog filter. Linux matches them by case, and testers write both.
pub fn both_cases(extensions: &[&str]) -> Vec<String> {
    extensions.iter().flat_map(|e| [e.to_string(), e.to_ascii_uppercase()]).collect()
}

/// The filter a save dialog offers for a suggested file name.
pub fn save_filter(name: &str) -> Option<(&'static str, String)> {
    let ext = Path::new(name).extension()?.to_str()?;
    let label = match ext.to_ascii_lowercase().as_str() {
        "stdf" | "std" => "STDF file",
        "atdf" | "atd" => "ATDF file",
        "csv" => "CSV",
        "json" => "JSON",
        "txt" => "Text",
        "zip" => "Zip archive",
        _ => return None,
    };
    Some((label, ext.to_string()))
}

/// The folder each kind of dialog ("open", "save") was last used in, kept in `file`. Linux's dialog remembers nothing
/// of its own, and would otherwise open in the home folder every time.
#[derive(Default)]
pub struct LastDirs {
    file: Option<PathBuf>,
    dirs: HashMap<String, PathBuf>,
}

impl LastDirs {
    pub fn read(file: PathBuf) -> LastDirs {
        let dirs = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        LastDirs { file: Some(file), dirs }
    }

    /// Where a dialog of this kind should open. Saving starts beside the files opened until something has been saved.
    pub fn get(&self, kind: &str) -> Option<&Path> {
        [kind, "open"].iter().filter_map(|k| self.dirs.get(*k)).map(PathBuf::as_path).find(|d| d.is_dir())
    }

    /// Note the folder of a file that was chosen. Failing to keep it is not worth telling anyone about.
    pub fn remember(&mut self, kind: &str, chosen: &Path) {
        let Some(dir) = chosen.parent() else { return };
        self.dirs.insert(kind.into(), dir.to_path_buf());
        if let (Some(file), Ok(json)) = (&self.file, serde_json::to_vec(&self.dirs)) {
            if let Some(parent) = file.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(file, json);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("stdf-tools-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn touch(p: PathBuf) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b"x").unwrap();
    }

    #[test]
    fn a_dropped_folder_gives_its_test_files() {
        let d = scratch("folder");
        for f in ["b.STDF", "a.std.gz", "lot.zip", "notes.txt", "._b.stdf", "w/c.atdf", "w/x/d.atd", "w/x/y/e.stdf"] {
            touch(d.join(f));
        }
        let (files, note) = expand(std::slice::from_ref(&d));
        let names: Vec<_> = files.iter().map(|p| p.strip_prefix(&d).unwrap().to_str().unwrap().replace('\\', "/")).collect();
        assert_eq!(names, ["a.std.gz", "b.STDF", "lot.zip", "w/c.atdf", "w/x/d.atd"]);
        assert!(note.unwrap().contains("3 deep"));
        // A file dropped by itself is taken whatever its name.
        assert_eq!(expand(&[d.join("notes.txt")]).0.len(), 1);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_folder_with_nothing_to_open_says_so() {
        let d = scratch("empty");
        touch(d.join("readme.md"));
        let (files, note) = expand(std::slice::from_ref(&d));
        assert!(files.is_empty() && note.unwrap().contains("No STDF"));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_folder_is_remembered_for_each_kind_of_dialog() {
        let d = scratch("dirs");
        let (open, save) = (d.join("in"), d.join("out"));
        touch(open.join("a.stdf"));
        touch(save.join("b.csv"));
        let kept = d.join("config/last-dirs.json");
        let mut last = LastDirs::read(kept.clone());
        assert_eq!(last.get("open"), None);
        last.remember("open", &open.join("a.stdf"));
        assert_eq!(last.get("save"), Some(open.as_path()));
        last.remember("save", &save.join("b.csv"));
        let again = LastDirs::read(kept);
        assert_eq!((again.get("open"), again.get("save")), (Some(open.as_path()), Some(save.as_path())));
        std::fs::remove_dir_all(d).unwrap();
    }
}
