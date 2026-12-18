//! The command line never replaces one of its own inputs.

mod common;
use common::E;
use std::path::Path;
use std::process::Command;

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_stdf-tools")).args(args).output().unwrap()
}

fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}

fn scratch(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("stdf-overwrite-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn an_output_folder_that_holds_the_inputs_is_refused() {
    let dir = scratch("repair");
    let damaged = common::valid_file(E::Le)[..150].to_vec();
    let (a, b) = (dir.join("a.stdf"), dir.join("b.stdf"));
    std::fs::write(&a, &damaged).unwrap();
    std::fs::write(&b, &damaged).unwrap();
    // Several inputs into their own folder, one input into its own path, and the same through a different spelling.
    let spelled = dir.join("..").join(dir.file_name().unwrap());
    for args in [vec![s(&a), s(&b), "-o", s(&dir)], vec![s(&a), "-o", s(&a)], vec![s(&a), "-o", s(&spelled)]] {
        let o = run(&args);
        assert_eq!(o.status.code(), Some(2), "{args:?}");
        assert!(String::from_utf8_lossy(&o.stderr).contains("would be replaced"), "{args:?}");
        assert_eq!(std::fs::read(&a).unwrap(), damaged, "{args:?}: input changed");
        assert_eq!(std::fs::read(&b).unwrap(), damaged, "{args:?}: input changed");
    }
    // set has the same rule.
    let o = run(&["set", "mir.lot_id=X", s(&a), "-o", s(&a)]);
    assert_eq!(o.status.code(), Some(2));
    assert_eq!(std::fs::read(&a).unwrap(), damaged);
    // Another folder works, and --dry-run writes nothing anywhere.
    let other = dir.join("fixed");
    std::fs::create_dir_all(&other).unwrap();
    assert_eq!(run(&[s(&a), "-q", "-o", s(&other)]).status.code(), Some(1));
    assert!(other.join("a.stdf").exists());
    assert_ne!(std::fs::read(other.join("a.stdf")).unwrap(), damaged);
    assert_eq!(run(&[s(&a), s(&b), "-q", "--dry-run", "-o", s(&dir)]).status.code(), Some(1));
    assert_eq!(std::fs::read(&a).unwrap(), damaged);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn merge_will_not_write_over_an_input() {
    let dir = scratch("merge");
    let (a, b) = (dir.join("a.stdf"), dir.join("b.stdf"));
    let data = common::valid_file(E::Le);
    std::fs::write(&a, &data).unwrap();
    std::fs::write(&b, &data).unwrap();
    let o = run(&["merge", s(&a), s(&b), "-o", s(&a)]);
    assert_eq!(o.status.code(), Some(2));
    assert_eq!(std::fs::read(&a).unwrap(), data);
    std::fs::remove_dir_all(&dir).unwrap();
}
