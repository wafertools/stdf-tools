use std::path::{Path, PathBuf};
use std::process::ExitCode;
use stdf_tools::check::Options;
use stdf_tools::{decompress, repair_bytes, Format};

const USAGE: &str = "\
stdf-tools: repair incomplete or invalid STDF files and report what was wrong

usage: stdf-tools [repair] INPUT... [-o OUTPUT|DIR] [options]
       stdf-tools inspect INPUT... [--json] [--format FMT]   read-only summary; writes nothing
       stdf-tools export INPUT... -o DIR [--to csv] [--tables LIST]   tables of parts, results, bins, wafers, lots

  -o, --output PATH     repaired file (one input) or directory (several inputs)
      --report FILE     write the text report here (one input) or into DIR (several); default: print to stderr
      --json FILE       also write the report as JSON
      --to FMT          convert to stdf | atdf (default: keep the input's format)
      --format FMT      stdf | atdf | auto (default auto: decided from content)
      --dry-run         report only; write no repaired file
      --no-atr          do not add an Audit Trail Record when something was changed
      --no-synthesise   do not create missing FAR/MIR/PCR/MRR or PIR/PRR, WIR/WRR partners
      --drop-unclosed-parts  drop a part that has no PRR instead of closing it with a placeholder PRR
      --drop-unknown    drop records of a type the spec does not define
  -j, --jobs N          files repaired at once (default: all cores)
  -q, --quiet           print only the summary line per file
  -h, --help

exit status: 0 clean, 1 something was repaired or flagged, 2 a file could not be recovered";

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
    no_fold: bool,
    jobs: usize,
    quiet: bool,
}

fn parse_args(argv: Vec<String>) -> Result<Args, String> {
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
        no_fold: false,
        jobs: std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1),
        quiet: false,
    };
    let mut it = argv.into_iter();
    while let Some(s) = it.next() {
        let mut val = |name: &str| it.next().ok_or_else(|| format!("{name} needs a value"));
        match s.as_str() {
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
    if a.inputs.is_empty() {
        return Err("no input file".into());
    }
    if a.inputs.len() > 1 && !a.dry_run && a.output.is_none() {
        return Err("several inputs need -o DIR (or --dry-run)".into());
    }
    Ok(a)
}

fn out_path(a: &Args, input: &Path) -> Option<PathBuf> {
    let o = a.output.as_ref()?;
    if a.inputs.len() > 1 || o.is_dir() {
        let name = input.file_name()?;
        // A compressed input is written decompressed, so drop the codec suffix.
        let mut n = name.to_string_lossy().to_string();
        for ext in [".gz", ".bz2"] {
            if let Some(s) = n.strip_suffix(ext) {
                n = s.to_string();
            }
        }
        Some(o.join(n))
    } else {
        Some(o.clone())
    }
}

fn numbered(p: &Path, n: usize) -> PathBuf {
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let name = match p.extension() {
        Some(e) => format!("{stem}_{n:03}.{}", e.to_string_lossy()),
        None => format!("{stem}_{n:03}"),
    };
    p.with_file_name(name)
}

fn report_path(base: &Option<PathBuf>, a: &Args, input: &Path, ext: &str) -> Option<PathBuf> {
    let b = base.as_ref()?;
    if a.inputs.len() > 1 || b.is_dir() {
        let stem = input.file_name()?.to_string_lossy().to_string();
        Some(b.join(format!("{stem}.{ext}")))
    } else {
        Some(b.clone())
    }
}

fn now() -> u32 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as u32).unwrap_or(0)
}

/// One file: returns its exit code and a line for the summary.
fn run_one(a: &Args, input: &Path) -> (i32, String, String) {
    let raw = match std::fs::read(input) {
        Ok(d) => d,
        Err(e) => return (2, format!("{}: cannot read: {e}", input.display()), String::new()),
    };
    let data = match decompress(raw) {
        Ok(d) => d,
        Err(e) => return (2, format!("{}: cannot decompress: {e}", input.display()), String::new()),
    };
    let opts = Options {
        synthesise: a.synthesise,
        drop_unknown: a.drop_unknown,
        drop_unclosed_parts: a.drop_unclosed,
        fold_runs: !a.no_fold,
        to: a.to,
        audit_time: if a.atr { Some(now()) } else { None },
        ..Options::default()
    };
    let out = repair_bytes(&input.display().to_string(), &data, a.format, &opts);
    let code = out.report.exit_code();
    let text = out.report.to_text();
    if !a.dry_run {
        if let Some(p) = out_path(a, input) {
            let n = out.pieces.len();
            for (i, bytes) in out.pieces.iter().enumerate() {
                // Several files found in one input are written as NAME_001.ext, NAME_002.ext, ...
                let target = if n > 1 { numbered(&p, i + 1) } else { p.clone() };
                if let Err(e) = std::fs::write(&target, bytes) {
                    return (2, format!("{}: cannot write {}: {e}", input.display(), target.display()), text);
                }
            }
        }
    }
    if let Some(p) = report_path(&a.report, a, input, "report.txt") {
        let _ = std::fs::write(p, &text);
    }
    if let Some(p) = report_path(&a.json, a, input, "report.json") {
        let _ = std::fs::write(p, out.report.to_json());
    }
    let r = &out.report;
    let line = format!(
        "{}: {} - {} records read, {} repaired, {} dropped, {} synthesised; {} error, {} warning",
        input.display(),
        match code {
            0 => "clean",
            1 => "repaired",
            _ => "unrecoverable",
        },
        r.records_read,
        r.records_repaired,
        r.records_dropped,
        r.records_synthesised,
        r.count(stdf_tools::report::Severity::Error),
        r.count(stdf_tools::report::Severity::Warning)
    ) + &if out.pieces.len() > 1 { format!("; split into {} files", out.pieces.len()) } else { String::new() };
    (code, line, text)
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
    for p in &inputs {
        let raw = match std::fs::read(p) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("{}: cannot read: {e}", p.display());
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
                eprintln!("{}: cannot decompress: {e}", p.display());
                worst = 2;
                continue;
            }
        };
        let s = stdf_tools::summary::summarise_bytes(&p.display().to_string(), &data, format, compression);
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
    for p in &inputs {
        let raw = match std::fs::read(p) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("{}: cannot read: {e}", p.display());
                worst = 2;
                continue;
            }
        };
        let data = match decompress(raw) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("{}: cannot decompress: {e}", p.display());
                worst = 2;
                continue;
            }
        };
        let mut stem = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
        for ext in [".gz", ".bz2", ".stdf", ".atdf", ".std", ".atd"] {
            if let Some(s) = stem.strip_suffix(ext) {
                stem = s.to_string();
            }
        }
        let opened = Outputs::new(&tables, |t| {
            let f = std::fs::File::create(dir.join(format!("{stem}.{}.csv", t.name())))?;
            Ok(Box::new(std::io::BufWriter::new(f)))
        });
        let mut out = match opened {
            Ok(o) => o,
            Err(e) => {
                eprintln!("{}: cannot write: {e}", p.display());
                worst = 2;
                continue;
            }
        };
        match export_bytes(&p.display().to_string(), &data, format, &mut out) {
            Err(e) => {
                eprintln!("{}: {e}", p.display());
                worst = 2;
            }
            Ok(x) if x.fatal.is_some() => {
                eprintln!("{}: cannot be read: {}", p.display(), x.fatal.unwrap_or_default());
                worst = 2;
            }
            Ok(x) => {
                worst = worst.max(x.exit_code);
                let rows: Vec<String> = tables.iter().map(|&t| format!("{} {}", x.rows[Table::ALL.iter().position(|&a| a == t).unwrap_or(0)], t.name())).collect();
                println!("{}: {} file(s); rows: {}", p.display(), x.files, rows.join(", "));
            }
        }
    }
    ExitCode::from(worst as u8)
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
                "repair" => {
                    argv.remove(0);
                    return real_main(argv);
                }
                _ => {}
            }
        }
    }
    real_main(argv)
}

fn real_main(argv: Vec<String>) -> ExitCode {
    let a = match parse_args(argv) {
        Ok(a) => a,
        Err(e) => {
            if e.is_empty() {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            eprintln!("stdf-tools: {e}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    if a.inputs.len() > 1 {
        if let Some(o) = &a.output {
            let _ = std::fs::create_dir_all(o);
        }
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let results = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..a.jobs.min(a.inputs.len()) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if i >= a.inputs.len() {
                    break;
                }
                let r = run_one(&a, &a.inputs[i]);
                results.lock().unwrap().push((i, r));
            });
        }
    });
    let mut res = results.into_inner().unwrap();
    res.sort_by_key(|(i, _)| *i);
    let mut worst = 0;
    for (_, (code, line, text)) in &res {
        worst = worst.max(*code);
        println!("{line}");
        if !a.quiet && a.report.is_none() && a.inputs.len() == 1 {
            eprintln!("{text}");
        }
    }
    ExitCode::from(worst as u8)
}
