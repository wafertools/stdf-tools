//! Repairs incomplete or invalid STDF (and, in time, ATDF) test data files and reports what was wrong.
//!
//! Every check, default and repair traces to a section of the specifications in `specs/`; the report names it.

pub mod atdf;
pub mod check;
pub mod layout;
pub mod record;
pub mod report;
pub mod stdf;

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
    /// The repaired file when the input held exactly one file; `None` when nothing could be recovered or the input was split.
    pub output: Option<Vec<u8>>,
    /// Every repaired file, in order. One entry unless several files were found joined end to end.
    pub pieces: Vec<Vec<u8>>,
    pub report: Report,
}

impl Outcome {
    fn failed(report: Report) -> Outcome {
        Outcome { output: None, pieces: Vec::new(), report }
    }
    fn done(pieces: Vec<Vec<u8>>, report: Report) -> Outcome {
        Outcome { output: if pieces.len() == 1 { pieces.first().cloned() } else { None }, pieces, report }
    }
}

/// Repair the records of one input, splitting it first if several files are joined end to end.
fn finish(recs: Vec<record::Rec>, order: record::Order, same: Format, opts: &Options, report: &mut Report) -> Vec<Vec<u8>> {
    report.records_read = recs.len() as u64;
    let groups = check::split_streams(recs, report);
    let mut pieces = Vec::new();
    for g in groups {
        let recs = check::repair(g, order, opts, report);
        report.records_repaired += recs.iter().filter(|r| r.repaired).count() as u64;
        report.records_written += recs.len() as u64;
        pieces.push(match opts.to.unwrap_or(same) {
            Format::Stdf => stdf::write(&recs, order),
            Format::Atdf => atdf::write(&recs, report),
        });
    }
    pieces
}

/// Repair one file's bytes.
pub fn repair_bytes(name: &str, data: &[u8], format: Option<Format>, opts: &Options) -> Outcome {
    let format = format.unwrap_or_else(|| detect_format(data));
    let mut report = Report::new(name, format.label());
    let parsed = match format {
        Format::Stdf => stdf::parse(data, &mut report).map(|p| (p.recs, p.order)),
        Format::Atdf => atdf::parse(data, &mut report).map(|p| (p.recs, p.order)),
    };
    match parsed {
        Err(e) => {
            report.fatal = Some(e);
            Outcome::failed(report)
        }
        Ok((recs, order)) => {
            let pieces = finish(recs, order, format, opts, &mut report);
            Outcome::done(pieces, report)
        }
    }
}
