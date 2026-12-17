//! Repairs incomplete or invalid STDF (and, in time, ATDF) test data files and reports what was wrong.
//!
//! Every check, default and repair traces to a section of the specifications in `specs/`; the report names it.

pub mod atdf;
mod atdf_view;
pub mod check;
pub mod combine;
pub mod edit;
pub mod engine;
pub mod session;
pub mod set;
pub mod archive;
pub mod export;
pub mod flags;
pub(crate) mod fold;
pub mod inspect;
pub mod layout;
pub mod record;
pub mod report;
pub mod stdf;
pub mod summary;
pub mod time;
pub mod usual;
#[cfg(feature = "wasm")]
pub mod wasm;

use check::Options;
use report::Report;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Stdf,
    Atdf,
}

impl Format {
    pub fn label(self) -> &'static str {
        match self {
            Format::Stdf => "STDF",
            Format::Atdf => "ATDF",
        }
    }
}

/// Tell the formats apart from content: an ATDF file starts with the text "FAR:".
/// A damaged file that starts with neither is taken to be STDF.
pub fn detect_format(data: &[u8]) -> Format {
    let head = &data[..data.len().min(8)];
    if head.starts_with(b"FAR:") {
        Format::Atdf
    } else {
        Format::Stdf
    }
}

/// Undo .gz or .bz2 compression, recognised by content.
pub fn decompress(data: Vec<u8>) -> Result<Vec<u8>, String> {
    use std::io::Read;
    if data.starts_with(&[0x1f, 0x8b]) {
        let mut out = Vec::new();
        flate2::read::MultiGzDecoder::new(&data[..]).read_to_end(&mut out).map_err(|e| format!("gzip: {e}"))?;
        return Ok(out);
    }
    if data.starts_with(b"BZh") {
        let mut out = Vec::new();
        bzip2::read::MultiBzDecoder::new(&data[..]).read_to_end(&mut out).map_err(|e| format!("bzip2: {e}"))?;
        return Ok(out);
    }
    Ok(data)
}

pub struct Outcome {
    /// Every repaired file, in order. One entry unless several files were found joined end to end.
    pub pieces: Vec<Vec<u8>>,
    /// The records of each repaired file, for showing their values.
    pub groups: Vec<Vec<record::Rec>>,
    /// The byte order the records are in.
    pub order: record::Order,
    pub report: Report,
}

impl Outcome {
    /// The repaired file when the input held exactly one file; `None` when nothing could be recovered or the input was split.
    /// A view of `pieces`, not a second copy: on a large file a copy would double the memory the result takes.
    pub fn output(&self) -> Option<&Vec<u8>> {
        if self.pieces.len() == 1 { self.pieces.first() } else { None }
    }

    fn failed(report: Report) -> Outcome {
        Outcome { pieces: Vec::new(), groups: Vec::new(), order: record::Order::Le, report }
    }
    fn done(pieces: Vec<Vec<u8>>, groups: Vec<Vec<record::Rec>>, order: record::Order, report: Report) -> Outcome {
        Outcome { pieces, groups, order, report }
    }
}

/// Repair the records of one input, splitting it first if several files are joined end to end.
fn finish(recs: Vec<record::Rec>, data: &[u8], order: record::Order, same: Format, opts: &Options, report: &mut Report) -> (Vec<Vec<u8>>, Vec<Vec<record::Rec>>) {
    report.records_read = recs.iter().map(|r| r.count()).sum();
    // What reading the input already put right. It goes into the audit record of the file it was found in.
    let read = report.issues.len();
    let groups = check::split_streams(recs, report);
    let starts: Vec<u64> = groups.iter().map(|g| g.first().map(|r| r.at).unwrap_or(0)).collect();
    let mut pieces = Vec::new();
    let mut kept = Vec::new();
    for (i, g) in groups.into_iter().enumerate() {
        let from = if i == 0 { 0 } else { starts[i] };
        let until = starts.get(i + 1).copied().unwrap_or(u64::MAX);
        let mut opts = opts.clone();
        opts.to = Some(opts.to.unwrap_or(same));
        opts.earlier.extend(report.issues[..read].iter().filter(|x| x.action.changes_file() && (from..until).contains(&x.at.unwrap_or(0))).map(|x| (x.action, x.rec.clone(), x.field.clone())));
        let mut recs = check::repair(g, data, order, &opts, report);
        // Records ATDF cannot hold are left out here rather than when writing, so that the records kept for viewing
        // and editing are the records of the file.
        if opts.to.unwrap_or(same) == Format::Stdf {
            recs.retain(|r| match stdf::over_long(r, order) {
                Some(n) => {
                    report.records_written += 1; // taken off again by too_long
                    stdf::too_long(r, n, report);
                    false
                }
                None => true,
            });
        }
        if opts.to.unwrap_or(same) == Format::Atdf {
            recs.retain(|r| {
                let keep = r.run.is_some() || atdf::has_form(r);
                if !keep {
                    report.records_written += 1; // taken off again by no_form
                    atdf::no_form(r, report);
                }
                keep
            });
        }
        report.records_repaired += recs.iter().filter(|r| r.repaired).count() as u64;
        report.records_written += recs.iter().map(|r| r.count()).sum::<u64>();
        pieces.push(match opts.to.unwrap_or(same) {
            Format::Stdf => stdf::write(&recs, order, data, report),
            Format::Atdf => atdf::write(&recs, order, data, report),
        });
        kept.push(recs);
    }
    (pieces, kept)
}

/// Repair one file's bytes.
pub fn repair_bytes(name: &str, data: &[u8], format: Option<Format>, opts: &Options) -> Outcome {
    let format = format.unwrap_or_else(|| detect_format(data));
    let mut report = Report::new(name, format.label());
    let parsed = match format {
        Format::Stdf => stdf::parse_with(data, opts.fold_runs, &mut report).map(|p| (p.recs, p.order)),
        Format::Atdf => atdf::parse_with(data, opts.fold_runs, &mut report).map(|p| (p.recs, p.order)),
    };
    match parsed {
        Err(e) => {
            report.fatal = Some(e);
            Outcome::failed(report)
        }
        Ok((recs, order)) => {
            let (pieces, groups) = finish(recs, data, order, format, opts, &mut report);
            if report.fatal.is_some() {
                return Outcome::failed(report);
            }
            // The output must never differ from the input without the report saying so.
            let explained = report.issues.iter().any(|i| i.action.changes_file() || i.action == report::Action::Normalised);
            if !explained && pieces.len() == 1 && opts.to.map(|t| t == format).unwrap_or(true) && pieces[0] != data {
                report.add(
                    report::Severity::Info,
                    None,
                    "-",
                    None,
                    "-",
                    "the file is written in the standard form: the bytes differ from the input, but every record has the same values",
                    report::Action::Normalised,
                    None,
                );
            }
            Outcome::done(pieces, groups, order, report)
        }
    }
}
