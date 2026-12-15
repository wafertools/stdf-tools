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
    /// The repaired file; `None` when nothing could be recovered.
    pub output: Option<Vec<u8>>,
    pub report: Report,
}

/// Repair one file's bytes.
pub fn repair_bytes(name: &str, data: &[u8], format: Option<Format>, opts: &Options) -> Outcome {
    let format = format.unwrap_or_else(|| detect_format(data));
    let mut report = Report::new(name, format.label());
    match format {
        Format::Stdf => match stdf::parse(data, &mut report) {
            Err(e) => {
                report.fatal = Some(e);
                Outcome { output: None, report }
            }
            Ok(parsed) => {
                report.records_read = parsed.recs.len() as u64;
                let order = parsed.order;
                let recs = check::repair(parsed.recs, order, opts, &mut report);
                report.records_repaired = recs.iter().filter(|r| r.repaired).count() as u64;
                report.records_written = recs.len() as u64;
                let bytes = match opts.to.unwrap_or(Format::Stdf) {
                    Format::Stdf => stdf::write(&recs, order),
                    Format::Atdf => atdf::write(&recs, &mut report),
                };
                Outcome { output: Some(bytes), report }
            }
        },
        Format::Atdf => match atdf::parse(data, &mut report) {
            Err(e) => {
                report.fatal = Some(e);
                Outcome { output: None, report }
            }
            Ok(parsed) => {
                report.records_read = parsed.recs.len() as u64;
                let order = parsed.order;
                let recs = check::repair(parsed.recs, order, opts, &mut report);
                report.records_repaired = recs.iter().filter(|r| r.repaired).count() as u64;
                report.records_written = recs.len() as u64;
                let bytes = match opts.to.unwrap_or(Format::Atdf) {
                    Format::Atdf => atdf::write(&recs, &mut report),
                    Format::Stdf => stdf::write(&recs, order),
                };
                Outcome { output: Some(bytes), report }
            }
        },
    }
}
