//! The browser build: the same repair, called from JavaScript (see `web/`).

use crate::check::Options;
use crate::{decompress, inspect, repair_bytes, Format, Outcome};
use wasm_bindgen::prelude::*;

/// One repaired input. Large byte arrays are copied out one piece at a time.
#[wasm_bindgen]
pub struct Repaired {
    out: Outcome,
    /// The input after decompression: stretches of records that were left in it are read from here.
    data: Vec<u8>,
    ext: &'static str,
}

#[wasm_bindgen]
impl Repaired {
    /// 0 clean, 1 repaired, 2 unrecoverable.
    pub fn exit_code(&self) -> i32 {
        self.out.report.exit_code()
    }
    pub fn report_json(&self) -> String {
        self.out.report.to_json()
    }
    pub fn report_text(&self) -> String {
        self.out.report.to_text()
    }
    pub fn fatal(&self) -> Option<String> {
        self.out.report.fatal.clone()
    }
    /// The number of files in the result: more than one when the input held several files joined end to end.
    pub fn piece_count(&self) -> usize {
        self.out.pieces.len()
    }
    pub fn piece(&self, i: usize) -> Vec<u8> {
        self.out.pieces.get(i).cloned().unwrap_or_default()
    }
    /// "stdf" or "atdf": what the pieces are.
    pub fn extension(&self) -> String {
        self.ext.to_string()
    }
    /// `count` records of piece `i` starting at `from`, as JSON with each value as text and a mark on each value the tool wrote.
    pub fn records_json(&self, i: usize, from: usize, count: usize) -> String {
        match self.out.groups.get(i) {
            Some(g) => inspect::records_json(g, &self.data, self.out.order, &self.out.report.issues, from, count),
            None => "{\"total\":0,\"records\":[]}".into(),
        }
    }
}

fn fmt(s: &str) -> Option<Format> {
    match s {
        "stdf" => Some(Format::Stdf),
        "atdf" => Some(Format::Atdf),
        _ => None,
    }
}

/// `format` and `to` are "stdf", "atdf", or anything else for "decide from the content" / "keep the input's format".
#[wasm_bindgen]
#[allow(clippy::too_many_arguments)]
pub fn repair(name: &str, data: &[u8], format: &str, to: &str, synthesise: bool, drop_unknown: bool, drop_unclosed_parts: bool, add_atr: bool, now: u32) -> Repaired {
    console_error_panic_hook::set_once();
    let opts = Options { synthesise, drop_unknown, drop_unclosed_parts, audit_time: if add_atr { Some(now) } else { None }, to: fmt(to), ..Options::default() };
    // Compressed input arrives as raw bytes with no file name to go by, so it is recognised by content.
    let (bytes, note) = match decompress(data.to_vec()) {
        Ok(b) => (b, None),
        Err(e) => (Vec::new(), Some(e)),
    };
    let mut out = repair_bytes(name, &bytes, fmt(format), &opts);
    if let Some(e) = note {
        out.report.fatal = Some(format!("cannot decompress: {e}"));
        out.pieces.clear();
        out.groups.clear();
    }
    let input = fmt(format).unwrap_or_else(|| crate::detect_format(&bytes));
    let ext = match fmt(to).unwrap_or(input) {
        Format::Stdf => "stdf",
        Format::Atdf => "atdf",
    };
    Repaired { out, data: bytes, ext }
}
