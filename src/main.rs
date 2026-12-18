use std::path::{Path, PathBuf};
use std::process::ExitCode;
use stdf_tools::check::Options;
use stdf_tools::archive::{plain_name, sources, Source};
use stdf_tools::report::{Action, Report};
use stdf_tools::set::{set_values, Sets};
use stdf_tools::{decompress, repair_bytes, Format};

const USAGE: &str = "\
stdf-tools: repair incomplete or invalid STDF files and report what was wrong

usage: stdf-tools [repair] INPUT... [-o OUTPUT|DIR] [options]
       stdf-tools set RECORD.FIELD=VALUE... INPUT... -o OUTPUT|DIR   change lot and wafer values without repairing
       stdf-tools inspect INPUT... [--json] [--format FMT]   read-only summary; writes nothing
       stdf-tools export INPUT... -o DIR [--to csv] [--tables LIST]   tables of parts, results, bins, wafers, lots
       stdf-tools split INPUT... -o DIR [--by wafer|head]   one complete file for each wafer (or head)
       stdf-tools merge INPUT... -o FILE|DIR   several files of one lot as one complete file

  -o, --output PATH     repaired file (one input) or directory (several inputs); - writes to stdout
      --report FILE     write the text report here (one input) or into DIR (several); default: print to stderr
      --json FILE       also write the report as JSON
      --to FMT          convert to stdf | atdf (default: keep the input's format)
      --format FMT      stdf | atdf | auto (default auto: decided from content)
      --dry-run         report only; write no repaired file
      --no-atr          do not add an Audit Trail Record when something was changed
      --no-synthesise   do not create missing MIR/PCR/MRR or PIR/PRR, WIR/WRR partners (a missing FAR is
                        always added: the file cannot be read without it)
      --drop-unclosed-parts  drop a part that has no PRR instead of closing it with a placeholder PRR
      --drop-unknown    drop records of a type the spec does not define
      --add-summaries   add HBR, SBR and TSR records, counted from the parts and results, when the file has none
  -j, --jobs N          files repaired at once (default: all cores)
  -q, --quiet           print only the summary line per file
  -h, --help

An INPUT of - is read from stdin. With -o - the report and summary go to stderr.

An output file is never one of the inputs: give -o a different folder.

exit status: 0 clean, 1 something was repaired or flagged, 2 a file could not be recovered";

const SET_USAGE: &str = "\
stdf-tools set: change lot and wafer values in STDF or ATDF files without repairing them

usage: stdf-tools set RECORD.FIELD=VALUE... INPUT... -o OUTPUT|DIR [options]

  RECORD.FIELD=VALUE    a value in MIR, MRR, WIR, WRR, WCR or SDR, such as mir.lot_id=ABC123
  -o, --output PATH     new file (one input) or directory (several inputs); - writes to stdout
      --wafer ID        the wafer that wir.* and wrr.* values are for, when a file has more than one
      --dry-run         report only; write no file
      --no-atr          do not add an Audit Trail Record
      --report FILE     write the text report here (one input) or into DIR (several); default: print to stderr
      --json FILE       also write the report as JSON
      --format FMT      stdf | atdf | auto (default auto: decided from content)
  -j, --jobs N          files changed at once (default: all cores)
  -q, --quiet           print only the summary line per file
  -h, --help

Only the named values change; every other record is copied as it is. A file with no wafer records gets a WIR and a WRR
when a wir.* or wrr.* value is set. A damaged file is refused: repair it first, for example
  stdf-tools repair in.stdf -o - | stdf-tools set mir.lot_id=ABC123 - -o out.stdf
An INPUT of - is read from stdin. With -o - the report and summary go to stderr.

exit status: 0 done, 2 no file written";

struct Args {
    inputs: Vec<PathBuf>,
    output: Option<PathBuf>,
    report: Option<PathBuf>,
    json: Option<PathBuf>,
    format: Option<Format>,
    to: Option<Format>,
    dry_run: bool,
    atr: bool,
    synthesise: bool,
    drop_unknown: bool,
    drop_unclosed: bool,
    add_summaries: bool,
    no_fold: bool,
    /// The values of the `set` command; `None` repairs.
    sets: Option<Sets>,
    jobs: usize,
    quiet: bool,
}

/// Whether an argument of `set` is RECORD.FIELD=VALUE rather than a file.
fn is_assignment(s: &str) -> bool {
    let word = |w: &str| !w.is_empty() && w.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    let name = s.split_once('=').and_then(|(name, _)| name.split_once('.'));
    name.is_some_and(|(r, f)| r.len() == 3 && word(r) && word(f)) && !Path::new(s).exists()
}

/// `set_only`: the arguments of the `set` command, which takes its values as arguments and never repairs.
fn parse_args(argv: Vec<String>, set_only: bool) -> Result<Args, String> {
    let mut a = Args {
        inputs: vec![],
        output: None,
        report: None,
        json: None,
        format: None,
        to: None,
        dry_run: false,
        atr: true,
        synthesise: true,
        drop_unknown: false,
        drop_unclosed: false,
        add_summaries: false,
        no_fold: false,
        sets: None,
        jobs: std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1),
        quiet: false,
    };
    let mut sets = Sets::default();
    let mut it = argv.into_iter();
    while let Some(s) = it.next() {
        let mut val = |name: &str| it.next().ok_or_else(|| format!("{name} needs a value"));
        match s.as_str() {
            "--to" | "--add-summaries" | "--no-synthesise" | "--drop-unknown" | "--drop-unclosed-parts" | "--no-fold" if set_only => {
                return Err(format!("{s} is not an option of set"));
            }
            v if set_only && is_assignment(v) => sets.push(v)?,
            "--wafer" if set_only => sets.wafer = Some(val("--wafer")?),
            "--set" | "--no-repair" | "--wafer" => return Err(format!("{s} is not an option here: use stdf-tools set RECORD.FIELD=VALUE")),
            "-h" | "--help" => return Err(String::new()),
            "-o" | "--output" => a.output = Some(val("--output")?.into()),
            "--report" => a.report = Some(val("--report")?.into()),
            "--json" => a.json = Some(val("--json")?.into()),
            "--format" => {
                a.format = match val("--format")?.as_str() {
                    "stdf" => Some(Format::Stdf),
                    "atdf" => Some(Format::Atdf),
                    "auto" => None,
                    o => return Err(format!("unknown format {o}")),
                }
            }
            "--to" => {
                a.to = match val("--to")?.as_str() {
                    "stdf" => Some(Format::Stdf),
                    "atdf" => Some(Format::Atdf),
                    o => return Err(format!("unknown format {o}")),
                }
            }
            "--dry-run" => a.dry_run = true,
            "--no-atr" => a.atr = false,
            "--add-summaries" => a.add_summaries = true,
            "--no-synthesise" => a.synthesise = false,
            "--drop-unknown" => a.drop_unknown = true,
            "--drop-unclosed-parts" => a.drop_unclosed = true,
            "--no-fold" => a.no_fold = true,
            "-j" | "--jobs" => a.jobs = val("--jobs")?.parse::<usize>().map_err(|e| e.to_string())?.max(1),
            "-q" | "--quiet" => a.quiet = true,
            f if f.starts_with('-') && f.len() > 1 => return Err(format!("unknown option {f}")),
            _ => a.inputs.push(s.into()),
        }
    }
    if set_only && sets.list.is_empty() {
        return Err("no value to set: give RECORD.FIELD=VALUE".into());
    }
    if a.inputs.is_empty() {
        return Err("no input file".into());
    }
    if a.inputs.iter().any(|p| p.as_os_str() == "-") && a.output.as_ref().is_some_and(|o| !is_stdout(o) && o.is_dir()) {
        return Err("stdin has no file name: give -o a file, or -".into());
    }
    if a.inputs.len() > 1 && a.output.as_ref().is_some_and(|o| is_stdout(o)) {
        return Err("-o - takes one input".into());
    }
    if a.inputs.len() > 1 && !a.dry_run && a.output.is_none() {
        return Err("several inputs need -o DIR (or --dry-run)".into());
    }
    if set_only {
        if a.output.is_none() && !a.dry_run {
            return Err("set needs -o (or --dry-run)".into());
        }
        if sets.wafer.is_some() && !sets.sets_wafer_values() {
            return Err("--wafer applies to wir.* and wrr.* values, and none is given".into());
        }
        a.sets = Some(sets);
    }
    Ok(a)
}

fn is_stdout(p: &Path) -> bool {
    p.as_os_str() == "-"
}

/// Write an output file, or to stdout for "-".
fn write_out(p: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let done = if is_stdout(p) {
        let mut out = std::io::stdout().lock();
        out.write_all(bytes).and_then(|_| out.flush())
    } else {
        std::fs::write(p, bytes)
    };
    done.map_err(|e| format!("cannot write {}: {e}", if is_stdout(p) { "stdout".into() } else { p.display().to_string() }))
}

/// Whether writing `target` would replace one of the `inputs` (the same file, however each path is spelled). A file that
/// does not exist yet cannot be an input.
fn clobbers(inputs: &[PathBuf], target: &Path) -> bool {
    let Ok(t) = std::fs::canonicalize(target) else { return false };
    inputs.iter().any(|i| i.as_os_str() != "-" && std::fs::canonicalize(i).is_ok_and(|c| c == t))
}

const CLOBBER_HELP: &str = "give -o a folder other than the one the inputs are in, so that an input is never replaced";

fn out_path(a: &Args, many: bool, name: &str) -> Option<PathBuf> {
    let o = a.output.as_ref()?;
    if many || (!is_stdout(o) && o.is_dir()) {
        Some(o.join(name))
    } else {
        Some(o.clone())
    }
}

/// The name an input's repaired file gets in an output folder: a compressed input is written decompressed, and a
/// converted one takes the extension of its new format.
fn out_name(input: &Source, to: Option<Format>) -> String {
    let n = plain_name(&input.name);
    let Some(to) = to else { return n };
    let ext = match to {
        Format::Stdf => "stdf",
        Format::Atdf => "atdf",
    };
    match n.rsplit_once('.') {
        Some((stem, e)) if ["stdf", "std", "atdf", "atd"].contains(&e.to_ascii_lowercase().as_str()) => {
            if matches!((e.to_ascii_lowercase().as_str(), to), ("stdf" | "std", Format::Stdf) | ("atdf" | "atd", Format::Atdf)) {
                n
            } else {
                format!("{stem}.{ext}")
            }
        }
        _ => format!("{n}.{ext}"),
    }
}

/// `name`, or `name_2`, `name_3`, ... before its extension when an earlier output already has it. Names are compared
/// without regard to case, as Windows and macOS do.
fn unique(used: &mut std::collections::HashSet<String>, name: &str) -> String {
    match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => unique_with(used, s, &format!(".{e}")),
        _ => unique_with(used, name, ""),
    }
}

fn unique_with(used: &mut std::collections::HashSet<String>, stem: &str, ext: &str) -> String {
    let mut out = format!("{stem}{ext}");
    let mut n = 2;
    while !used.insert(out.to_lowercase()) {
        out = format!("{stem}_{n}{ext}");
        n += 1;
    }
    out
}

fn numbered(p: &Path, n: usize) -> PathBuf {
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let name = match p.extension() {
        Some(e) => format!("{stem}_{n:03}.{}", e.to_string_lossy()),
        None => format!("{stem}_{n:03}"),
    };
    p.with_file_name(name)
}

fn report_path(base: &Option<PathBuf>, many: bool, name: &str, ext: &str) -> Option<PathBuf> {
    let b = base.as_ref()?;
    if many || b.is_dir() {
        Some(b.join(format!("{name}.{ext}")))
    } else {
        Some(b.clone())
    }
}

fn now() -> u32 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as u32).unwrap_or(0)
}

/// One file: returns its exit code and a line for the summary.
fn run_one(a: &Args, many: bool, input: &Source, name: &str) -> (i32, String, String) {
    let raw = match input.read() {
        Ok(d) => d,
        Err(e) => return (2, format!("{}: {e}", input.label), String::new()),
    };
    let data = match decompress(raw) {
        Ok(d) => d,
        Err(e) => return (2, format!("{}: cannot decompress: {e}", input.label), String::new()),
    };
    let opts = Options {
        synthesise: a.synthesise,
        drop_unknown: a.drop_unknown,
        drop_unclosed_parts: a.drop_unclosed,
        add_summaries: a.add_summaries,
        fold_runs: !a.no_fold,
        to: a.to,
        audit_time: if a.atr { Some(now()) } else { None },
        ..Options::default()
    };
    if let Some(sets) = &a.sets {
        return set_one(a, sets, many, input, name, &data);
    }
    let out = repair_bytes(&input.label, &data, a.format, &opts);
    let code = out.report.exit_code();
    let text = out.report.to_text();
    if !a.dry_run {
        if let Some(p) = out_path(a, many, name) {
            let n = out.pieces.len();
            if n > 1 && is_stdout(&p) {
                return (2, format!("{}: the input holds {n} files, which cannot all go to stdout; give -o a file or folder", input.label), text);
            }
            for (i, bytes) in out.pieces.iter().enumerate() {
                // Several files found in one input are written as NAME_001.ext, NAME_002.ext, ...
                let target = if n > 1 { numbered(&p, i + 1) } else { p.clone() };
                if let Err(e) = write_out(&target, bytes) {
                    return (2, format!("{}: {e}", input.label), text);
                }
            }
        }
    }
    if let Err(e) = write_reports(a, many, name, &out.report) {
        return (2, format!("{}: {e}", input.label), text);
    }
    let r = &out.report;
    let left = r.not_repaired();
    let line = format!(
        "{}: {} - {} records read, {} repaired, {} dropped, {} synthesised; {} error, {} warning",
        input.label,
        match code {
            0 => "clean",
            1 if left > 0 => "not fully repaired",
            1 => "repaired",
            _ => "unrecoverable",
        },
        r.records_read,
        r.records_repaired,
        r.records_dropped,
        r.records_synthesised,
        r.count(stdf_tools::report::Severity::Error),
        r.count(stdf_tools::report::Severity::Warning)
    ) + &if left > 0 { format!("; {left} could not be repaired") } else { String::new() }
        + &if out.pieces.len() > 1 { format!("; split into {} files", out.pieces.len()) } else { String::new() };
    (code, line, text)
}

fn write_reports(a: &Args, many: bool, name: &str, report: &Report) -> Result<(), String> {
    for (p, body) in [(report_path(&a.report, many, name, "report.txt"), report.to_text()), (report_path(&a.json, many, name, "report.json"), report.to_json())] {
        if let Some(p) = p {
            std::fs::write(&p, body).map_err(|e| format!("cannot write {}: {e}", p.display()))?;
        }
    }
    Ok(())
}

/// One file of the `set` command: the values are set and nothing else is changed.
fn set_one(a: &Args, sets: &Sets, many: bool, input: &Source, name: &str, data: &[u8]) -> (i32, String, String) {
    let (out, report) = set_values(&input.label, data, a.format, sets, a.atr.then(now));
    let text = report.to_text();
    if let Err(e) = write_reports(a, many, name, &report) {
        return (2, format!("{}: {e}", input.label), text);
    }
    let Some(bytes) = out else {
        return (2, format!("{}: no file written: {}", input.label, report.fatal.unwrap_or_default()), text);
    };
    if let (false, Some(p)) = (a.dry_run, out_path(a, many, name)) {
        if let Err(e) = write_out(&p, &bytes) {
            return (2, format!("{}: {e}", input.label), text);
        }
    }
    let n = report.issues.iter().filter(|i| i.action == Action::Edited).count();
    (0, format!("{}: {n} value(s) changed", input.label), text)
}

const INSPECT_USAGE: &str = "\
stdf-tools inspect: a read-only summary of STDF or ATDF files; nothing is written

usage: stdf-tools inspect INPUT... [--json] [--format FMT]

      --json            print the summary as JSON (one object per input, one per line)
      --format FMT      stdf | atdf | auto (default auto: decided from content)
  -h, --help

exit status: 0 clean, 1 the file can be repaired, 2 a file could not be read";

/// `stdf-tools inspect`: summarise each input without writing anything.
fn inspect_main(args: Vec<String>) -> ExitCode {
    let (mut inputs, mut json, mut format) = (Vec::<PathBuf>::new(), false, None);
    let mut it = args.into_iter();
    while let Some(s) = it.next() {
        match s.as_str() {
            "-h" | "--help" => {
                println!("{INSPECT_USAGE}");
                return ExitCode::SUCCESS;
            }
            "--json" => json = true,
            "--format" => {
                format = match it.next().as_deref() {
                    Some("stdf") => Some(Format::Stdf),
                    Some("atdf") => Some(Format::Atdf),
                    Some("auto") => None,
                    o => {
                        eprintln!("stdf-tools inspect: unknown format {}\n\n{INSPECT_USAGE}", o.unwrap_or("(none)"));
                        return ExitCode::from(2);
                    }
                }
            }
            f if f.starts_with('-') && f.len() > 1 => {
                eprintln!("stdf-tools inspect: unknown option {f}\n\n{INSPECT_USAGE}");
                return ExitCode::from(2);
            }
            _ => inputs.push(s.into()),
        }
    }
    if inputs.is_empty() {
        eprintln!("stdf-tools inspect: no input file\n\n{INSPECT_USAGE}");
        return ExitCode::from(2);
    }
    let mut worst = 0;
    let (srcs, notes) = sources(&inputs);
    for n in &notes {
        eprintln!("{n}");
    }
    if srcs.is_empty() {
        worst = 2;
    }
    for p in &srcs {
        let raw = match p.read() {
            Ok(d) => d,
            Err(e) => {
                eprintln!("{}: {e}", p.label);
                worst = 2;
                continue;
            }
        };
        let compression = if raw.starts_with(&[0x1f, 0x8b]) {
            Some("gzip")
        } else if raw.starts_with(b"BZh") {
            Some("bzip2")
        } else {
            None
        };
        let data = match decompress(raw) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("{}: cannot decompress: {e}", p.label);
                worst = 2;
                continue;
            }
        };
        let s = stdf_tools::summary::summarise_bytes(&p.label, &data, format, compression);
        worst = worst.max(s.exit_code);
        if json {
            print!("{}", s.to_json());
        } else {
            println!("{}", s.to_text());
        }
    }
    ExitCode::from(worst as u8)
}

const EXPORT_USAGE: &str = "\
stdf-tools export: write the tables of STDF or ATDF files as CSV

usage: stdf-tools export INPUT... -o DIR [options]

  -o, --output DIR      folder for the tables; made if it does not exist (required)
      --to FMT          csv (the only format so far)
      --tables LIST     comma-separated: parts,results,bins,wafers,lots (default: all)
      --format FMT      stdf | atdf | auto (default auto: decided from content)
  -h, --help

Each input writes NAME.parts.csv, NAME.results.csv and so on. The tables come from the file as repaired with the default
options (the input is not changed). A row holding a value the repair wrote has written_by_tool = true. Results are one row
for each result. Times are the tester's local time; no time zone is applied.

exit status: 0 clean, 1 the file needed repair first, 2 a file could not be read";

/// `stdf-tools export`: the tables of each input as CSV files.
fn export_main(args: Vec<String>) -> ExitCode {
    use stdf_tools::export::{export_bytes, Outputs, Table};
    let (mut inputs, mut dir, mut format) = (Vec::<PathBuf>::new(), None::<PathBuf>, None);
    let mut tables: Vec<Table> = Table::ALL.to_vec();
    let mut it = args.into_iter();
    let fail = |m: String| {
        eprintln!("stdf-tools export: {m}\n\n{EXPORT_USAGE}");
        ExitCode::from(2)
    };
    while let Some(s) = it.next() {
        match s.as_str() {
            "-h" | "--help" => {
                println!("{EXPORT_USAGE}");
                return ExitCode::SUCCESS;
            }
            "-o" | "--output" => match it.next() {
                Some(v) => dir = Some(v.into()),
                None => return fail("--output needs a folder".into()),
            },
            "--to" => match it.next().as_deref() {
                Some("csv") => {}
                Some("parquet") => return fail("parquet is not available yet; use csv".into()),
                o => return fail(format!("unknown format {}", o.unwrap_or("(none)"))),
            },
            "--tables" => match it.next() {
                Some(list) => {
                    let mut t = Vec::new();
                    for n in list.split(',') {
                        match Table::from_name(n.trim()) {
                            Some(x) => t.push(x),
                            None => return fail(format!("unknown table {n}")),
                        }
                    }
                    tables = t;
                }
                None => return fail("--tables needs a list".into()),
            },
            "--format" => {
                format = match it.next().as_deref() {
                    Some("stdf") => Some(Format::Stdf),
                    Some("atdf") => Some(Format::Atdf),
                    Some("auto") => None,
                    o => return fail(format!("unknown format {}", o.unwrap_or("(none)"))),
                }
            }
            f if f.starts_with('-') && f.len() > 1 => return fail(format!("unknown option {f}")),
            _ => inputs.push(s.into()),
        }
    }
    let Some(dir) = dir else { return fail("no output folder (-o DIR)".into()) };
    if inputs.is_empty() {
        return fail("no input file".into());
    }
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("stdf-tools export: cannot make {}: {e}", dir.display());
        return ExitCode::from(2);
    }
    let mut worst = 0;
    let (srcs, notes) = sources(&inputs);
    for n in &notes {
        eprintln!("{n}");
    }
    if srcs.is_empty() {
        worst = 2;
    }
    let mut used = std::collections::HashSet::new();
    for p in &srcs {
        let raw = match p.read() {
            Ok(d) => d,
            Err(e) => {
                eprintln!("{}: {e}", p.label);
                worst = 2;
                continue;
            }
        };
        let data = match decompress(raw) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("{}: cannot decompress: {e}", p.label);
                worst = 2;
                continue;
            }
        };
        let mut stem = plain_name(&p.name);
        if let Some((s, e)) = stem.rsplit_once('.') {
            if ["stdf", "atdf", "std", "atd"].contains(&e.to_ascii_lowercase().as_str()) {
                stem = s.to_string();
            }
        }
        // Two inputs with one name get NAME and NAME_2, so that their tables do not write over each other.
        let stem = unique_with(&mut used, &stem, "");
        let opened = Outputs::new(&tables, |t| {
            let f = std::fs::File::create(dir.join(format!("{stem}.{}.csv", t.name())))?;
            Ok(Box::new(std::io::BufWriter::new(f)))
        });
        let mut out = match opened {
            Ok(o) => o,
            Err(e) => {
                eprintln!("{}: cannot write: {e}", p.label);
                worst = 2;
                continue;
            }
        };
        match export_bytes(&p.label, &data, format, &mut out) {
            Err(e) => {
                eprintln!("{}: {e}", p.label);
                worst = 2;
            }
            Ok(x) if x.fatal.is_some() => {
                eprintln!("{}: cannot be read: {}", p.label, x.fatal.unwrap_or_default());
                worst = 2;
            }
            Ok(x) => {
                worst = worst.max(x.exit_code);
                let rows: Vec<String> = tables.iter().map(|&t| format!("{} {}", x.rows[Table::ALL.iter().position(|&a| a == t).unwrap_or(0)], t.name())).collect();
                println!("{}: {} file(s); rows: {}", p.label, x.files, rows.join(", "));
            }
        }
    }
    ExitCode::from(worst as u8)
}

const SPLIT_USAGE: &str = "\
stdf-tools split: write one complete file for each wafer (or head) of STDF or ATDF files

usage: stdf-tools split INPUT... -o DIR [options]

  -o, --output DIR      folder for the files; made if it does not exist (required)
      --by KEY          wafer (default) | head
      --to FMT          stdf | atdf (default: the input's format)
      --no-atr          do not add an Audit Trail Record
      --format FMT      stdf | atdf | auto (default auto: decided from content)
  -h, --help

Each output has its own FAR, MIR and MRR and is named LOT_WAFER.stdf (LOT_head1.stdf for --by head). The input is repaired
first, as `repair` would, and the repaired file is what is split. Summary records are rebuilt for the parts each file holds:
PCR, HBR and SBR counts are counted from the parts; TSR statistics are not stated, because a wafer's share cannot be read
from the lot's totals. WRRs stay as the tester wrote them.

exit status: 0 done, 2 a file could not be read or split";

/// The files of one input after repair, ready to split or merge.
fn read_streams(p: &Source, format: Option<Format>) -> Result<Vec<stdf_tools::combine::Source>, String> {
    let raw = p.read().map_err(|e| format!("{}: {e}", p.label))?;
    let data = decompress(raw).map_err(|e| format!("{}: cannot decompress: {e}", p.label))?;
    stdf_tools::combine::load(&p.label, &data, format).map_err(|e| format!("{}: cannot be read: {e}", p.label))
}

fn parse_format(v: Option<String>) -> Result<Option<Format>, String> {
    match v.as_deref() {
        Some("stdf") => Ok(Some(Format::Stdf)),
        Some("atdf") => Ok(Some(Format::Atdf)),
        Some("auto") => Ok(None),
        o => Err(format!("unknown format {}", o.unwrap_or("(none)"))),
    }
}

/// `stdf-tools split`.
fn split_main(args: Vec<String>) -> ExitCode {
    use stdf_tools::combine::{split, By};
    let (mut inputs, mut dir, mut format, mut to, mut by, mut atr) = (Vec::<PathBuf>::new(), None::<PathBuf>, None, None, By::Wafer, true);
    let mut it = args.into_iter();
    let fail = |m: String| {
        eprintln!("stdf-tools split: {m}\n\n{SPLIT_USAGE}");
        ExitCode::from(2)
    };
    while let Some(s) = it.next() {
        match s.as_str() {
            "-h" | "--help" => {
                println!("{SPLIT_USAGE}");
                return ExitCode::SUCCESS;
            }
            "-o" | "--output" => match it.next() {
                Some(v) => dir = Some(v.into()),
                None => return fail("--output needs a folder".into()),
            },
            "--by" => match it.next().as_deref() {
                Some("wafer") => by = By::Wafer,
                Some("head") => by = By::Head,
                o => return fail(format!("cannot split by {}; use wafer or head", o.unwrap_or("(none)"))),
            },
            "--to" => match parse_format(it.next()) {
                Ok(Some(f)) => to = Some(f),
                _ => return fail("--to needs stdf or atdf".into()),
            },
            "--format" => match parse_format(it.next()) {
                Ok(f) => format = f,
                Err(e) => return fail(e),
            },
            "--no-atr" => atr = false,
            f if f.starts_with('-') && f.len() > 1 => return fail(format!("unknown option {f}")),
            _ => inputs.push(s.into()),
        }
    }
    let Some(dir) = dir else { return fail("-o DIR is required".into()) };
    if inputs.is_empty() {
        return fail("no input file".into());
    }
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("stdf-tools split: cannot make {}: {e}", dir.display());
        return ExitCode::from(2);
    }
    let (srcs, notes) = sources(&inputs);
    for n in &notes {
        eprintln!("{n}");
    }
    let mut worst = if srcs.is_empty() { 2 } else { 0 };
    let now = if atr { Some(now()) } else { None };
    let mut used = std::collections::HashSet::new();
    for p in &srcs {
        let streams = match read_streams(p, format) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("{e}");
                worst = 2;
                continue;
            }
        };
        let mut written = 0;
        for s in &streams {
            match split(s, by, to, now) {
                Ok(outs) => {
                    for o in outs {
                        let name = unique(&mut used, &o.name);
                        if clobbers(&inputs, &dir.join(&name)) {
                            eprintln!("{}: {name} is one of the inputs and was not written; {CLOBBER_HELP}", p.label);
                            worst = 2;
                            continue;
                        }
                        if let Err(e) = std::fs::write(dir.join(&name), &o.bytes) {
                            eprintln!("{}: cannot write {name}: {e}", p.label);
                            worst = 2;
                            continue;
                        }
                        written += 1;
                    }
                }
                Err(e) => {
                    eprintln!("{}: {e}", s.name);
                    worst = 2;
                }
            }
        }
        println!("{}: {} file(s) written", p.label, written);
    }
    ExitCode::from(worst as u8)
}

const MERGE_USAGE: &str = "\
stdf-tools merge: join STDF or ATDF files of one lot into one complete file

usage: stdf-tools merge INPUT... -o FILE|DIR [options]

  -o, --output PATH     the merged file, or a folder (the file is then named LOT_merged.stdf)
      --to FMT          stdf | atdf (default: the first input's format)
      --check           show what would be merged and what blocks it; write nothing
      --no-atr          do not add an Audit Trail Record
      --format FMT      stdf | atdf | auto (default auto: decided from content)
  -h, --help

Wafers are kept in the order the inputs are given. The inputs must be of one lot (lot, part type and job agree), have the
same wafer configuration and pin maps, and no wafer may be in two of them; otherwise nothing is written and each reason
is printed. The merged file has the first input's header with the earliest start time, one MRR with the latest finish time,
and PCR, HBR, SBR and TSR rebuilt (counts added; test time is not stated). Inputs are repaired first, as `repair` would.

exit status: 0 done, 2 blocked or a file could not be read";

/// `stdf-tools merge`.
fn merge_main(args: Vec<String>) -> ExitCode {
    use stdf_tools::combine::{merge, merge_check};
    let (mut inputs, mut out, mut format, mut to, mut check, mut atr) = (Vec::<PathBuf>::new(), None::<PathBuf>, None, None, false, true);
    let mut it = args.into_iter();
    let fail = |m: String| {
        eprintln!("stdf-tools merge: {m}\n\n{MERGE_USAGE}");
        ExitCode::from(2)
    };
    while let Some(s) = it.next() {
        match s.as_str() {
            "-h" | "--help" => {
                println!("{MERGE_USAGE}");
                return ExitCode::SUCCESS;
            }
            "-o" | "--output" => match it.next() {
                Some(v) => out = Some(v.into()),
                None => return fail("--output needs a file or folder".into()),
            },
            "--to" => match parse_format(it.next()) {
                Ok(Some(f)) => to = Some(f),
                _ => return fail("--to needs stdf or atdf".into()),
            },
            "--format" => match parse_format(it.next()) {
                Ok(f) => format = f,
                Err(e) => return fail(e),
            },
            "--check" => check = true,
            "--no-atr" => atr = false,
            f if f.starts_with('-') && f.len() > 1 => return fail(format!("unknown option {f}")),
            _ => inputs.push(s.into()),
        }
    }
    if inputs.is_empty() {
        return fail("no input file".into());
    }
    if out.is_none() && !check {
        return fail("-o FILE is required (or --check)".into());
    }
    let (srcs, notes) = sources(&inputs);
    for n in &notes {
        eprintln!("{n}");
    }
    let mut streams = Vec::new();
    for p in &srcs {
        match read_streams(p, format) {
            Ok(s) => streams.extend(s),
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::from(2);
            }
        }
    }
    if streams.len() < 2 {
        eprintln!("stdf-tools merge: two or more files are needed to merge (found {})", streams.len());
        return ExitCode::from(2);
    }
    let refs: Vec<&stdf_tools::combine::Source> = streams.iter().collect();
    let c = merge_check(&refs);
    if check {
        println!("{:<10} {}", "", streams.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join(" | "));
        for r in &c.rows {
            println!("{:<10} {}{}", r.label, r.values.join(" | "), if r.differs { "   <- differs" } else { "" });
        }
        println!("{} parts on {} wafers; the merged file would be {}", c.parts, c.wafers, c.name);
    }
    for w in &c.warnings {
        eprintln!("note: {w}");
    }
    if !c.blockers.is_empty() {
        for b in &c.blockers {
            eprintln!("cannot merge: {b}");
        }
        return ExitCode::from(2);
    }
    if check {
        println!("nothing blocks the merge");
        return ExitCode::SUCCESS;
    }
    let merged = match merge(&refs, to, if atr { Some(now()) } else { None }, None) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("stdf-tools merge: {e}");
            return ExitCode::from(2);
        }
    };
    let target = match out {
        Some(o) if o.is_dir() || o.to_string_lossy().ends_with('/') => {
            let _ = std::fs::create_dir_all(&o);
            o.join(&merged.name)
        }
        Some(o) => o,
        None => unreachable!("checked above"),
    };
    if clobbers(&inputs, &target) {
        eprintln!("stdf-tools merge: {} is one of the inputs and would be replaced; {CLOBBER_HELP}", target.display());
        return ExitCode::from(2);
    }
    if let Err(e) = std::fs::write(&target, &merged.bytes) {
        eprintln!("stdf-tools merge: cannot write {}: {e}", target.display());
        return ExitCode::from(2);
    }
    for n in &merged.notes {
        eprintln!("note: {n}");
    }
    println!("{}: {} parts on {} wafers from {} files", target.display(), merged.parts, merged.wafers, streams.len());
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    // Subcommands: `inspect` is new; `repair` is the original behaviour and stays the default. A file that is really
    // called "inspect" or "repair" is taken as a file.
    let mut argv: Vec<String> = std::env::args().skip(1).collect();
    if let Some(first) = argv.first().cloned() {
        if !Path::new(&first).exists() {
            match first.as_str() {
                "inspect" => return inspect_main(argv.split_off(1)),
                "export" => return export_main(argv.split_off(1)),
                "split" => return split_main(argv.split_off(1)),
                "merge" => return merge_main(argv.split_off(1)),
                "set" => return run(argv.split_off(1), true),
                "repair" => {
                    argv.remove(0);
                    return run(argv, false);
                }
                _ => {}
            }
        }
    }
    run(argv, false)
}

/// `repair` (the default command), or `set`.
fn run(argv: Vec<String>, set_only: bool) -> ExitCode {
    let usage = if set_only { SET_USAGE } else { USAGE };
    let command = if set_only { "stdf-tools set" } else { "stdf-tools" };
    let a = match parse_args(argv, set_only) {
        Ok(a) => a,
        Err(e) => {
            if e.is_empty() {
                println!("{usage}");
                return ExitCode::SUCCESS;
            }
            eprintln!("{command}: {e}\n\n{usage}");
            return ExitCode::from(2);
        }
    };
    let (inputs, notes) = sources(&a.inputs);
    for n in &notes {
        eprintln!("{n}");
    }
    if inputs.is_empty() {
        return ExitCode::from(2);
    }
    let many = inputs.len() > 1;
    if many && !a.dry_run && a.output.is_none() {
        eprintln!("stdf-tools: several inputs need -o DIR (or --dry-run)");
        return ExitCode::from(2);
    }
    if many {
        for d in [&a.output, &a.report, &a.json].into_iter().flatten() {
            if let Err(e) = std::fs::create_dir_all(d) {
                eprintln!("stdf-tools: cannot make {}: {e}", d.display());
                return ExitCode::from(2);
            }
        }
    }
    let to_stdout = a.output.as_ref().is_some_and(|o| is_stdout(o));
    if many && to_stdout {
        eprintln!("stdf-tools: -o - takes one input; this zip archive holds several");
        return ExitCode::from(2);
    }
    if many && a.sets.as_ref().is_some_and(Sets::sets_wafer_id) {
        eprintln!("stdf-tools: a wafer ID cannot be set in several files at once");
        return ExitCode::from(2);
    }
    // Two inputs with one name (from two folders, say) must not write over each other.
    let mut used = std::collections::HashSet::new();
    let names: Vec<String> = inputs.iter().map(|i| unique(&mut used, &out_name(i, a.to))).collect();
    if !a.dry_run && !to_stdout {
        for n in &names {
            if let Some(p) = out_path(&a, many, n) {
                if clobbers(&a.inputs, &p) {
                    eprintln!("stdf-tools: {} is one of the inputs and would be replaced; {CLOBBER_HELP}", p.display());
                    return ExitCode::from(2);
                }
            }
        }
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let results = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..a.jobs.min(inputs.len()) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if i >= inputs.len() {
                    break;
                }
                let r = run_one(&a, many, &inputs[i], &names[i]);
                results.lock().unwrap().push((i, r));
            });
        }
    });
    let mut res = results.into_inner().unwrap();
    res.sort_by_key(|(i, _)| *i);
    let mut worst = 0;
    for (_, (code, line, text)) in &res {
        worst = worst.max(*code);
        // Stdout carries the file when -o is "-".
        if to_stdout {
            eprintln!("{line}");
        } else {
            println!("{line}");
        }
        if !a.quiet && a.report.is_none() && !many {
            eprintln!("{text}");
        }
    }
    ExitCode::from(worst as u8)
}
