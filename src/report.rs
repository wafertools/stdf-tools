//! The issue list: one entry per defect, with a position, record, field, spec reference, the problem, the action taken
//! and a severity. Rendered as text or JSON.

use std::collections::BTreeMap;
use std::fmt::Write as _;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// The file is valid here; worth knowing.
    Info,
    /// Not what the spec allows, and nothing was lost by correcting it.
    Warning,
    /// Data was missing or wrong and a value was dropped, defaulted or synthesised.
    Error,
}

impl Severity {
    pub fn label(self) -> &'static str {
        match self {
            Severity::Info => "info",
            Severity::Warning => "warning",
            Severity::Error => "error",
        }
    }
}

/// What the tool did about a defect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Left as it was.
    Kept,
    /// The spec's own missing/invalid encoding was written.
    Defaulted,
    /// No spec encoding exists; a placeholder was written. It is not a measurement.
    Placeholder,
    /// A value computed from other data in the file.
    Derived,
    /// Bytes or a record were removed.
    Dropped,
    /// A value or record was shortened.
    Truncated,
    /// A record was created.
    Synthesised,
    /// A record was moved to where the spec puts it.
    Moved,
    /// A value was changed to the nearest legal one.
    Corrected,
    /// A value was changed by the person using the editor.
    Edited,
    /// A record was removed by the person using the editor.
    Deleted,
    /// Valid input that is written in the standard form, so the bytes differ. Not a defect, and no data changes.
    Normalised,
    /// Something worth knowing about the file that needs no action and is not a defect.
    Noted,
}

impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Action::Kept => "left as it is",
            Action::Defaulted => "defaulted",
            Action::Placeholder => "placeholder",
            Action::Derived => "derived",
            Action::Dropped => "dropped",
            Action::Truncated => "truncated",
            Action::Synthesised => "synthesised",
            Action::Moved => "moved",
            Action::Corrected => "corrected",
            Action::Edited => "edited by you",
            Action::Deleted => "deleted by you",
            Action::Normalised => "rewritten",
            Action::Noted => "noted",
        }
    }
    /// Counts as a change to the file.
    pub fn changes_file(self) -> bool {
        !matches!(self, Action::Kept | Action::Normalised | Action::Noted)
    }
}

#[derive(Clone, Debug)]
pub struct Issue {
    pub severity: Severity,
    /// Byte offset (STDF) or 1-based line number (ATDF) in the input; None for file-level findings.
    pub at: Option<u64>,
    pub rec: String,
    pub field: Option<String>,
    pub spec: String,
    pub problem: String,
    pub action: Action,
    /// Text describing the value written, if any ("0", "space", ...).
    pub detail: Option<String>,
    /// Found or made after the file was edited: its position is in the edited file, not the input.
    pub edited: bool,
    /// Which record this is about, as (file number, record number from 0), where the record is known.
    pub link: Option<(usize, usize)>,
}

/// A problem text without its values, so that the same problem in many records reads as one.
fn shape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '"' {
            for q in chars.by_ref() {
                if q == '"' {
                    break;
                }
            }
            out.push_str("\"\"");
        } else if c.is_ascii_digit() {
            // A number, with its decimals or, after 0x, its hexadecimal digits.
            let hex = c == '0' && chars.peek() == Some(&'x');
            while chars.peek().is_some_and(|n| n.is_ascii_digit() || *n == '.' || (hex && (n.is_ascii_hexdigit() || *n == 'x'))) {
                chars.next();
            }
            out.push('#');
        } else {
            out.push(c);
        }
    }
    out
}

/// In the text report a problem type with more than `LIST_ALL` entries shows its first `SHOWN` and counts the rest.
const LIST_ALL: usize = 5;
const SHOWN: usize = 3;

#[derive(Default, Debug)]
pub struct Report {
    pub file: String,
    pub format: String,
    pub issues: Vec<Issue>,
    pub records_read: u64,
    pub records_written: u64,
    pub records_repaired: u64,
    pub records_dropped: u64,
    pub records_synthesised: u64,
    /// The input could not be recovered at all.
    pub fatal: Option<String>,
}

impl Report {
    pub fn new(file: &str, format: &str) -> Self {
        Report { file: file.to_string(), format: format.to_string(), ..Default::default() }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add(
        &mut self,
        severity: Severity,
        at: Option<u64>,
        rec: &str,
        field: Option<&str>,
        spec: &str,
        problem: impl Into<String>,
        action: Action,
        mut detail: Option<String>,
    ) {
        // A problem that is left alone says why: the spec gives no way to know the right value, so none is invented.
        if action == Action::Kept && severity != Severity::Info && detail.is_none() {
            detail = Some("the spec does not say what the right value is".into());
        }
        self.issues.push(Issue {
            severity,
            at,
            rec: rec.to_string(),
            field: field.map(|s| s.to_string()),
            spec: spec.to_string(),
            problem: problem.into(),
            action,
            detail,
            edited: false,
            link: None,
        });
    }

    pub fn count(&self, s: Severity) -> usize {
        self.issues.iter().filter(|i| i.severity == s).count()
    }

    /// Problems still in the repaired file, because the specification does not say what the right value is.
    pub fn not_repaired(&self) -> usize {
        self.issues.iter().filter(|i| i.action == Action::Kept && i.severity != Severity::Info).count()
    }

    /// 0 clean, 1 something was repaired or flagged, 2 could not recover.
    pub fn exit_code(&self) -> i32 {
        if self.fatal.is_some() {
            2
        } else if self.issues.iter().any(|i| i.severity != Severity::Info) {
            1
        } else {
            0
        }
    }

    /// For each issue, the number of its problem type (in order of first appearance), and the size of each type. Issues
    /// of one type have the same severity, record, field and action, and the same problem apart from the values in it.
    pub fn types(&self) -> (Vec<usize>, Vec<usize>) {
        let mut seen = std::collections::HashMap::new();
        let mut sizes: Vec<usize> = Vec::new();
        let of = self
            .issues
            .iter()
            .map(|i| {
                let key = (i.severity.label(), i.rec.as_str(), i.field.as_deref(), i.action.label(), shape(&i.problem));
                let next = sizes.len();
                let k = *seen.entry(key).or_insert(next);
                if k == next {
                    sizes.push(0);
                }
                sizes[k] += 1;
                k
            })
            .collect();
        (of, sizes)
    }

    pub fn to_text(&self) -> String {
        let mut o = String::new();
        let _ = writeln!(o, "stdf-tools report: {} ({})", self.file, self.format);
        let _ = writeln!(o, "{}", "=".repeat(60));
        if let Some(f) = &self.fatal {
            let _ = writeln!(o, "UNRECOVERABLE: {f}");
        }
        let _ = writeln!(
            o,
            "records read {}   written {}   repaired {}   dropped {}   synthesised {}",
            self.records_read, self.records_written, self.records_repaired, self.records_dropped, self.records_synthesised
        );
        let _ = writeln!(
            o,
            "issues: {} error, {} warning, {} info",
            self.count(Severity::Error),
            self.count(Severity::Warning),
            self.count(Severity::Info)
        );
        let mut by_rec: BTreeMap<&str, (usize, usize, usize)> = BTreeMap::new();
        for i in &self.issues {
            let e = by_rec.entry(i.rec.as_str()).or_default();
            match i.severity {
                Severity::Error => e.0 += 1,
                Severity::Warning => e.1 += 1,
                Severity::Info => e.2 += 1,
            }
        }
        if !by_rec.is_empty() {
            let _ = writeln!(o, "\nby record type (error / warning / info):");
            for (r, (e, w, i)) in &by_rec {
                let _ = writeln!(o, "  {r:<6} {e} / {w} / {i}");
            }
        }
        let placeholders = self.issues.iter().filter(|i| i.action == Action::Placeholder).count();
        if placeholders > 0 {
            let _ = writeln!(
                o,
                "\nNOTE: {placeholders} value(s) are placeholders the spec has no missing-value encoding for. They are not \
                 measurements; each is marked 'placeholder' below."
            );
        }
        let _ = writeln!(o, "\n{:<9} {:<10} {:<6} {:<10} {:<22} problem -> action", "severity", "position", "record", "field", "spec");
        let (of, sizes) = self.types();
        let mut shown = vec![0; sizes.len()];
        for (i, &k) in self.issues.iter().zip(&of) {
            if sizes[k] > LIST_ALL && shown[k] == SHOWN {
                continue;
            }
            shown[k] += 1;
            let at = i.at.map(|a| a.to_string()).unwrap_or_else(|| "-".into());
            let _ = write!(
                o,
                "{:<9} {:<10} {:<6} {:<10} {:<22} {} -> {}",
                i.severity.label(),
                at,
                i.rec,
                i.field.as_deref().unwrap_or("-"),
                i.spec,
                i.problem,
                i.action.label()
            );
            if let Some(d) = &i.detail {
                let _ = write!(o, " ({d})");
            }
            o.push('\n');
            if sizes[k] > LIST_ALL && shown[k] == SHOWN {
                let _ = writeln!(o, "{:<9} ... {} more like this; the JSON report lists every one", "", sizes[k] - SHOWN);
            }
        }
        o
    }

    pub fn to_json(&self) -> String {
        let mut o = String::new();
        o.push_str("{\n");
        let _ = writeln!(o, "  \"file\": {},", jstr(&self.file));
        let _ = writeln!(o, "  \"format\": {},", jstr(&self.format));
        match &self.fatal {
            Some(f) => {
                let _ = writeln!(o, "  \"fatal\": {},", jstr(f));
            }
            None => o.push_str("  \"fatal\": null,\n"),
        }
        let _ = writeln!(
            o,
            "  \"summary\": {{\"records_read\": {}, \"records_written\": {}, \"records_repaired\": {}, \"records_dropped\": {}, \"records_synthesised\": {}, \"errors\": {}, \"warnings\": {}, \"info\": {}}},",
            self.records_read,
            self.records_written,
            self.records_repaired,
            self.records_dropped,
            self.records_synthesised,
            self.count(Severity::Error),
            self.count(Severity::Warning),
            self.count(Severity::Info)
        );
        o.push_str("  \"issues\": [");
        let (of, _) = self.types();
        for (n, i) in self.issues.iter().enumerate() {
            if n > 0 {
                o.push(',');
            }
            let _ = write!(
                o,
                "\n    {{\"severity\": {}, \"at\": {}, \"record\": {}, \"field\": {}, \"spec\": {}, \"problem\": {}, \"action\": {}, \"detail\": {}, \"type\": {}{}}}",
                jstr(i.severity.label()),
                i.at.map(|a| a.to_string()).unwrap_or_else(|| "null".into()),
                jstr(&i.rec),
                i.field.as_deref().map(jstr).unwrap_or_else(|| "null".into()),
                jstr(&i.spec),
                jstr(&i.problem),
                jstr(i.action.label()),
                i.detail.as_deref().map(jstr).unwrap_or_else(|| "null".into()),
                of[n],
                format!("{}{}", if i.edited { ", \"edit\": true" } else { "" }, i.link.map(|(p, n)| format!(", \"piece\": {p}, \"index\": {n}")).unwrap_or_default())
            );
        }
        o.push_str("\n  ]\n}\n");
        o
    }
}

pub fn jstr(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(o, "\\u{:04x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o.push('"');
    o
}
