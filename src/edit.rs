//! Editing a repaired file: change field values and delete records.
//!
//! Edits are made on the bytes of a repaired file. Records that are not edited are copied as they are; an edited
//! record is decoded, changed, checked and encoded again. Every value is checked against its field's type and the
//! value checks the repair itself uses, so the editor adds no rules of its own: a value that the repair would call
//! wrong is refused, with the reason and the spec section.

use crate::layout::{Field, Miss, Ty};
use crate::record::{decode, flag_bit, missing_val, Order, Rec, Val};
use crate::report::{Action, Report, Severity};
use crate::{stdf, Format};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Where the data types are described.
const SPEC: &str = "STDF V4 p.8-10";

#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// Set the field to this text.
    Set(String),
    /// Give the field the spec's missing value.
    Missing,
    /// Set the ATDF field of that name to this ATDF text.
    Atdf(String),
    /// Remove the whole record.
    Delete,
}

#[derive(Clone, Debug)]
pub struct Edit {
    /// Position of the record in the file, from 0.
    pub index: usize,
    /// Empty for a deletion.
    pub field: String,
    pub change: Change,
}

/// One thing that was done, for the report.
#[derive(Clone, Debug)]
pub struct Note {
    pub record: String,
    pub field: Option<String>,
    pub old: String,
    pub new: String,
    /// Position of the record in the edited file (byte offset for STDF, line for ATDF); `None` for a deleted record.
    pub at: Option<u64>,
    pub action: Action,
    /// The record's position in the edited file, used to find `at`.
    pub(crate) index: usize,
    /// The record's position before the edits.
    pub old_index: usize,
}

pub struct Patched {
    pub bytes: Vec<u8>,
    pub notes: Vec<Note>,
    /// For each asked-for record that is still in the file: its old position and where it is now (byte offset for STDF,
    /// line for ATDF).
    pub moved: HashMap<usize, u64>,
}

#[derive(Clone, Debug)]
pub struct EditError {
    pub index: usize,
    pub field: String,
    pub message: String,
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('\\') => out.push('\\'),
            Some(o) => {
                out.push('\\');
                out.push(o);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// Edits as lines of `index TAB kind TAB field TAB text`, where kind is `set`, `missing`, `atdf` (the field is then an
/// ATDF name) or `delete`, and `\\`, `\n`
/// and `\t` stand for a backslash, a new line and a tab in the text.
pub fn parse_edits(text: &str) -> Result<Vec<Edit>, String> {
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        if line.is_empty() {
            continue;
        }
        let mut p = line.splitn(4, '\t');
        let index = p.next().and_then(|s| s.parse::<usize>().ok()).ok_or(format!("edit line {}: no record position", n + 1))?;
        let kind = p.next().unwrap_or("");
        let field = p.next().unwrap_or("").to_string();
        let value = unescape(p.next().unwrap_or(""));
        let change = match kind {
            "set" => Change::Set(value),
            "atdf" => Change::Atdf(value),
            "missing" => Change::Missing,
            "delete" => Change::Delete,
            k => return Err(format!("edit line {}: unknown kind {k:?}", n + 1)),
        };
        out.push(Edit { index, field, change });
    }
    Ok(out)
}

// ---- field facts ----------------------------------------------------------------------------------------------

fn uint_max(t: Ty) -> u64 {
    match t {
        Ty::U1 | Ty::B1 => 255,
        Ty::U2 => 65535,
        Ty::U4 => u32::MAX as u64,
        _ => u64::MAX,
    }
}

fn int_range(t: Ty) -> (i64, i64) {
    match t {
        Ty::I1 => (i8::MIN as i64, i8::MAX as i64),
        Ty::I2 => (i16::MIN as i64, i16::MAX as i64),
        _ => (i32::MIN as i64, i32::MAX as i64),
    }
}

fn scalar_hint(t: Ty) -> String {
    match t {
        Ty::U1 | Ty::U2 | Ty::U4 | Ty::U8 => format!("whole number, 0 to {}", uint_max(t)),
        Ty::I1 | Ty::I2 | Ty::I4 => {
            let (a, b) = int_range(t);
            format!("whole number, {a} to {b}")
        }
        Ty::R4 => "number (32-bit real)".into(),
        Ty::R8 => "number (64-bit real)".into(),
        Ty::C1 => "one character".into(),
        Ty::Cn => "text, up to 255 characters".into(),
        Ty::Sn => "text, up to 65535 characters".into(),
        Ty::B1 => "one byte: 0 to 255, or hexadecimal such as 0x1F".into(),
        Ty::Bn => "bytes in hexadecimal, such as 0x1A2B (up to 255 bytes)".into(),
        Ty::Dn => "bit count and bytes, such as 16 bits, 0xABCD".into(),
        Ty::N1 => "whole number, 0 to 15".into(),
        Ty::Vn => "not editable".into(),
    }
}

/// What the field accepts, in words.
pub fn hint(f: &Field) -> String {
    if f.ty == Ty::B1 && f.array.is_none() && f.name != "CONT_FLG" && (f.name.ends_with("FLG") || f.name == "OPT_FLAG") {
        return "tick the bits, or give one byte: 0 to 255, or hexadecimal such as 0x1F".into();
    }
    if crate::time::is_time(f) {
        return crate::time::HINT.into();
    }
    match f.array {
        Some((elem, _)) => format!("list separated by commas; each is a {}", scalar_hint(elem)),
        None => scalar_hint(f.ty),
    }
}

/// Fields that cannot be edited, with the reason.
pub fn read_only(rec: &Rec, f: &Field) -> Option<&'static str> {
    if rec.fields.iter().any(|g| matches!(g.array, Some((_, c)) if c == f.name)) {
        return Some("set from the list it counts; edit the list");
    }
    if rec.is("FAR") {
        return Some("describes the file's byte order and version");
    }
    match f.array {
        Some((Ty::Cn | Ty::Sn | Ty::Bn | Ty::Dn | Ty::C1, _)) => return Some("a list of text or bytes cannot be edited here"),
        _ => {}
    }
    if f.array.is_none() && f.ty == Ty::Vn {
        return Some("typed data cannot be edited here");
    }
    None
}

// ---- parsing a typed value ------------------------------------------------------------------------------------

fn parse_uint(s: &str) -> Result<u64, String> {
    let t = s.trim();
    let r = match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => u64::from_str_radix(h, 16),
        None => t.parse::<u64>(),
    };
    r.map_err(|_| format!("{t:?} is not a whole number"))
}

pub(crate) fn latin1(s: &str) -> Result<Vec<u8>, String> {
    s.chars()
        .map(|c| {
            let n = c as u32;
            if (0x20..0x7f).contains(&n) || (0xa0..=0xff).contains(&n) {
                Ok(n as u8)
            } else {
                Err(format!("{c:?} cannot be stored: a character is one byte, and only printable characters are accepted"))
            }
        })
        .collect()
}

fn hex_bytes(s: &str) -> Result<Vec<u8>, String> {
    let t = s.trim();
    let h = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).unwrap_or(t);
    if h.len() % 2 != 0 {
        return Err("hexadecimal needs two digits for each byte".into());
    }
    (0..h.len() / 2).map(|i| u8::from_str_radix(&h[2 * i..2 * i + 2], 16).map_err(|_| format!("{h:?} is not hexadecimal"))).collect()
}

fn parse_scalar(t: Ty, s: &str) -> Result<Val, String> {
    match t {
        Ty::U1 | Ty::U2 | Ty::U4 | Ty::U8 => {
            let v = parse_uint(s)?;
            if v > uint_max(t) {
                return Err(format!("{v} is above the maximum {}", uint_max(t)));
            }
            Ok(Val::U(v))
        }
        Ty::N1 => {
            let v = parse_uint(s)?;
            if v > 15 {
                return Err(format!("{v} is above the maximum 15"));
            }
            Ok(Val::U(v))
        }
        Ty::I1 | Ty::I2 | Ty::I4 => {
            let v: i64 = s.trim().parse().map_err(|_| format!("{:?} is not a whole number", s.trim()))?;
            let (a, b) = int_range(t);
            if v < a || v > b {
                return Err(format!("{v} is outside {a} to {b}"));
            }
            Ok(Val::I(v))
        }
        Ty::R4 | Ty::R8 => {
            let v: f64 = s.trim().parse().map_err(|_| format!("{:?} is not a number", s.trim()))?;
            if !v.is_finite() || (t == Ty::R4 && !(v as f32).is_finite()) {
                return Err("the value must be a finite number that fits the field".into());
            }
            Ok(Val::R(v))
        }
        Ty::C1 => {
            let b = latin1(s)?;
            if b.len() != 1 {
                return Err("this field holds exactly one character".into());
            }
            Ok(Val::C(b))
        }
        Ty::Cn | Ty::Sn => {
            let b = latin1(s)?;
            let max = if t == Ty::Cn { 255 } else { 65535 };
            if b.len() > max {
                return Err(format!("{} characters is above the maximum {max}", b.len()));
            }
            Ok(Val::C(b))
        }
        Ty::B1 => {
            let v = parse_uint(s)?;
            if v > 255 {
                return Err(format!("{v} does not fit in one byte"));
            }
            Ok(Val::B(vec![v as u8]))
        }
        Ty::Bn => {
            let b = hex_bytes(s)?;
            if b.len() > 255 {
                return Err(format!("{} bytes is above the maximum 255", b.len()));
            }
            Ok(Val::B(b))
        }
        Ty::Dn => {
            let (bits, hex) = s.split_once(',').ok_or("write the bit count, a comma and the bytes, such as 16 bits, 0xABCD")?;
            let bits: u32 = bits.trim().trim_end_matches("bits").trim().parse().map_err(|_| "the bit count is not a whole number".to_string())?;
            if bits > 65535 {
                return Err("the bit count is above the maximum 65535".into());
            }
            let b = hex_bytes(hex)?;
            if b.len() != (bits as usize).div_ceil(8) {
                return Err(format!("{bits} bits take {} byte(s); {} given", (bits as usize).div_ceil(8), b.len()));
            }
            Ok(Val::D(bits, b))
        }
        Ty::Vn => Err("typed data cannot be edited here".into()),
    }
}

/// A field's value from text.
pub fn parse_value(f: &Field, s: &str) -> Result<Val, String> {
    if crate::time::is_time(f) {
        if let Some(t) = crate::time::parse(s) {
            return Ok(Val::U(t));
        }
        if s.contains(['-', ':']) {
            return Err(format!("{:?} is not a date and time such as 2020-01-31 08:30:00", s.trim()));
        }
    }
    let Some((elem, _)) = f.array else { return parse_scalar(f.ty, s) };
    let t = s.trim();
    let t = t.strip_prefix('[').unwrap_or(t);
    let t = t.strip_suffix(']').unwrap_or(t);
    if t.trim().is_empty() {
        return Ok(Val::Arr(Vec::new()));
    }
    let mut out = Vec::new();
    for (i, part) in t.split(',').enumerate() {
        out.push(parse_scalar(elem, part).map_err(|e| format!("entry {}: {e}", i + 1))?);
    }
    if out.len() > 65535 {
        return Err("a list holds at most 65535 entries".into());
    }
    Ok(Val::Arr(out))
}

// ---- changing one record --------------------------------------------------------------------------------------

/// The value checks the repair uses, applied to the edited field: refuse what they would flag.
pub(crate) fn recheck(rec: &Rec, field: &str) -> Result<(), String> {
    let mut r = rec.clone();
    r.repaired = false;
    let mut scratch = Report::new("", "");
    crate::check::check_values(&mut r, &mut scratch);
    if let Some(i) = scratch.issues.iter().find(|i| i.field.as_deref() == Some(field) && i.severity != Severity::Info) {
        return Err(format!("{} ({})", i.problem, i.spec));
    }
    Ok(())
}

fn shown(rec: &Rec, i: usize) -> String {
    match &rec.vals[i] {
        None => "not present".into(),
        Some(v) => crate::inspect::show(v, rec.fields[i].array.map(|(t, _)| t).unwrap_or(rec.fields[i].ty)),
    }
}

/// Set a field, keeping counts and flags in step. Returns the old and new values as text.
pub fn change_field(rec: &mut Rec, field: &str, change: &Change) -> Result<(String, String), String> {
    let Some(i) = rec.idx(field) else { return Err(format!("{} has no field {field}", rec.name())) };
    let fields = rec.fields;
    let f = &fields[i];
    if let Some(why) = read_only(rec, f) {
        return Err(format!("{field} cannot be edited: {why}"));
    }
    let old = shown(rec, i);
    let value = match change {
        Change::Set(text) => parse_value(f, text).map_err(|e| format!("{e} ({SPEC})"))?,
        Change::Missing => {
            if !f.optional() {
                return Err(format!("{field} is required; the spec has no missing value for it (STDF V4 p.11)"));
            }
            if f.miss == Miss::Bit && flag_bit(rec.kind(), field).is_none() {
                return Err(format!("{field} has no flag that marks it missing"));
            }
            missing_val(f)
        }
        Change::Atdf(_) | Change::Delete => return Err("not a field change".into()),
    };
    // A reserved bit of a flag field must have the value the spec gives it.
    if let (Some(table), Val::B(b)) = (crate::flags::bits(rec.kind(), field), &value) {
        if let Some(&x) = b.first() {
            if let Some((bit, want)) = crate::flags::reserved_wrong(table, x) {
                let spec = rec.def.map(|d| d.spec).unwrap_or(SPEC);
                return Err(format!("bit {bit} of {field} is reserved and must be {} ({spec})", want as u8));
            }
        }
    }
    // The same value again is not a change: nothing is touched, and no flag moves.
    if change != &Change::Missing && rec.vals[i].as_ref() == Some(&value) {
        return Ok((old.clone(), old));
    }
    if let (Some((_, cname)), Val::Arr(a)) = (f.array, &value) {
        let n = a.len() as u64;
        // Arrays that share one count must keep the same length.
        for (j, g) in rec.fields.iter().enumerate() {
            if j != i && matches!(g.array, Some((_, c)) if c == cname) {
                if let Some(Val::Arr(other)) = &rec.vals[j] {
                    if other.len() as u64 != n {
                        return Err(format!("{field} and {} share the count {cname}, so they must keep the same number of entries ({} now)", g.name, other.len()));
                    }
                }
            }
        }
        rec.set(cname, Val::U(n));
    }
    rec.vals[i] = Some(value);
    // A flag marks a value invalid: a value that was just given is valid, and one made missing is not.
    if f.miss == Miss::Bit || change == &Change::Missing {
        if let Some((flag, bit)) = flag_bit(rec.kind(), field) {
            // A flag field the record leaves out marks every value it covers missing; giving one value writes the
            // flag with only that value's bit cleared.
            let had = rec.get(flag).and_then(|v| v.as_u());
            if had.is_some() || change != &Change::Missing {
                let b = had.unwrap_or(0xFF);
                let mut b = if change == &Change::Missing { b | (1 << bit) } else { b & !(1 << bit) };
                // PTR and MPR also say "no low (high) limit" in bit 6 (7): a limit that is given is there.
                if change != &Change::Missing && matches!(rec.kind(), "PTR" | "MPR") {
                    match field {
                        "LO_LIMIT" => b &= !0x40,
                        "HI_LIMIT" => b &= !0x80,
                        _ => {}
                    }
                }
                rec.set(flag, Val::B(vec![b as u8]));
            }
        }
    }
    recheck(rec, field)?;
    Ok((old, shown(rec, i)))
}

// ---- finding and patching records -----------------------------------------------------------------------------

fn rd16(b: &[u8], order: Order) -> usize {
    match order {
        Order::Le => b[0] as usize | (b[1] as usize) << 8,
        Order::Be => (b[0] as usize) << 8 | b[1] as usize,
    }
}

/// The record at `index` of a repaired file.
pub fn record_at(piece: &[u8], format: Format, order: Order, index: usize) -> Option<Rec> {
    match format {
        Format::Stdf => {
            let (mut pos, mut n) = (0usize, 0usize);
            while pos + 4 <= piece.len() {
                let len = rd16(&piece[pos..], order);
                let end = (pos + 4 + len).min(piece.len());
                if n == index {
                    let mut scratch = Report::new("", "");
                    return Some(decode(piece[pos + 2], piece[pos + 3], &piece[pos + 4..end], order, pos as u64, &mut scratch));
                }
                pos = end;
                n += 1;
            }
            None
        }
        Format::Atdf => crate::atdf::record_at(piece, index),
    }
}

/// Each field of the record at `index` as text, with the reason it cannot be edited, if it cannot. `None` text: not present.
pub fn values(piece: &[u8], format: Format, order: Order, index: usize) -> Option<(String, Vec<(String, Option<String>, Option<&'static str>)>)> {
    let rec = record_at(piece, format, order, index)?;
    let fields = rec.fields;
    let out = (0..fields.len()).map(|i| (fields[i].name.to_string(), rec.vals[i].as_ref().map(|_| shown(&rec, i)), read_only(&rec, &fields[i]))).collect();
    Some((rec.name(), out))
}

/// Check one change against the record it would apply to, without changing anything. Returns the value as it will show.
pub fn validate(piece: &[u8], format: Format, order: Order, index: usize, field: &str, change: &Change) -> Result<String, String> {
    let mut rec = record_at(piece, format, order, index).ok_or(format!("record {} does not exist", index + 1))?;
    change_in(&mut rec, field, change, format).map(|(_, new)| new)
}

/// `change_field` for a record of a file in `format`. ATDF separates fields with `|`, so its text cannot hold one.
pub(crate) fn change_in(rec: &mut Rec, field: &str, change: &Change, format: Format) -> Result<(String, String), String> {
    let (out, pipe) = match change {
        // A GDR, whose ATDF text does hold separators, cannot be edited.
        Change::Atdf(text) => (crate::atdf_view::change(rec, field, text)?, text.contains('|')),
        _ => {
            let out = change_field(rec, field, change)?;
            (out, matches!(rec.get(field), Some(Val::C(b)) if b.contains(&b'|')))
        }
    };
    if format == Format::Atdf && pipe {
        return Err("an ATDF file cannot hold \"|\" in a field, because it separates the fields".into());
    }
    Ok(out)
}

/// What to do with one record while a file is patched.
pub(crate) enum Step {
    /// Copy the record as it is.
    Copy,
    /// Leave it out.
    Drop,
    /// Write this record instead.
    Replace(Rec),
}

/// The state of one patch: the edits, what has been done, what went wrong.
pub(crate) struct Session<'a> {
    by_rec: BTreeMap<usize, Vec<&'a Edit>>,
    errors: Vec<EditError>,
    notes: Vec<Note>,
    /// Records written so far.
    kept: usize,
    /// Records read so far.
    seen: usize,
    /// Positions whose new place in the file is wanted.
    carry: HashSet<usize>,
    moved: HashMap<usize, u64>,
    format: Format,
}

impl<'a> Session<'a> {
    /// An edit that cannot be written.
    fn refuse(&mut self, index: usize, message: String) {
        self.errors.push(EditError { index, field: String::new(), message });
    }

    fn new(edits: &'a [Edit], carry: &[usize], format: Format) -> Self {
        let mut by_rec: BTreeMap<usize, Vec<&Edit>> = BTreeMap::new();
        for e in edits {
            by_rec.entry(e.index).or_default().push(e);
        }
        Session { by_rec, errors: Vec::new(), notes: Vec::new(), kept: 0, seen: 0, carry: carry.iter().copied().collect(), moved: HashMap::new(), format }
    }

    /// Decide what happens to the record at `index`. `read` decodes it, and is only called for a record that has edits.
    /// The number of notes made is returned so the caller can give them a position.
    pub(crate) fn step(&mut self, index: usize, read: impl FnOnce() -> Rec) -> (Step, usize) {
        self.seen = index + 1;
        let Some(list) = self.by_rec.get(&index).cloned() else {
            self.kept += 1;
            return (Step::Copy, 0);
        };
        let mut rec = read();
        if list.iter().any(|e| e.change == Change::Delete) {
            self.notes.push(Note { record: rec.name(), field: None, old: "record".into(), new: "deleted".into(), at: None, action: Action::Deleted, index: 0, old_index: index });
            return (Step::Drop, 0);
        }
        let before = self.notes.len();
        for e in list {
            match change_in(&mut rec, &e.field, &e.change, self.format) {
                Ok((old, new)) if old == new => {
                    let _ = (old, new);
                }
                Ok((old, new)) => {
                    // A blank ATDF field reads as such in the report.
                    let atdf = matches!(e.change, Change::Atdf(_));
                    let say = |s: String| if atdf && s.is_empty() { "blank".to_string() } else { s };
                    self.notes.push(Note { record: rec.name(), field: Some(e.field.clone()), old: say(old), new: say(new), at: None, action: Action::Edited, index: self.kept, old_index: index });
                }
                Err(m) => self.errors.push(EditError { index, field: e.field.clone(), message: m }),
            }
        }
        let made = self.notes.len() - before;
        self.kept += 1;
        if made == 0 {
            (Step::Copy, 0)
        } else {
            (Step::Replace(rec), made)
        }
    }

    /// The record at `index` is written at `at` in the new file.
    pub(crate) fn wrote(&mut self, index: usize, at: u64) {
        if self.carry.contains(&index) {
            self.moved.insert(index, at);
        }
    }

    /// Give the last `n` notes a position.
    pub(crate) fn place(&mut self, n: usize, at: u64) {
        let len = self.notes.len();
        for note in &mut self.notes[len - n..] {
            note.at = Some(at);
        }
    }

    fn finish(mut self, bytes: Vec<u8>) -> Result<Patched, Vec<EditError>> {
        if let Some(max) = self.by_rec.keys().next_back() {
            if *max >= self.seen {
                self.errors.push(EditError { index: *max, field: String::new(), message: format!("record {} does not exist; the file has {}", max + 1, self.seen) });
            }
        }
        if self.errors.is_empty() {
            Ok(Patched { bytes, notes: self.notes, moved: self.moved })
        } else {
            Err(self.errors)
        }
    }
}

/// Apply the edits to the records of a repaired file. Nothing is changed unless every edit is accepted.
pub fn patch(piece: &[u8], format: Format, order: Order, edits: &[Edit]) -> Result<Patched, Vec<EditError>> {
    patch_carry(piece, format, order, edits, &[])
}

/// As `patch`, and also says where the records at the positions in `carry` ended up.
pub fn patch_carry(piece: &[u8], format: Format, order: Order, edits: &[Edit], carry: &[usize]) -> Result<Patched, Vec<EditError>> {
    let mut sess = Session::new(edits, carry, format);
    let mut out: Vec<u8> = Vec::with_capacity(piece.len());
    match format {
        Format::Stdf => {
            let (mut pos, mut index) = (0usize, 0usize);
            while pos + 4 <= piece.len() {
                let len = rd16(&piece[pos..], order);
                let end = (pos + 4 + len).min(piece.len());
                let (step, made) = sess.step(index, || {
                    let mut scratch = Report::new("", "");
                    decode(piece[pos + 2], piece[pos + 3], &piece[pos + 4..end], order, pos as u64, &mut scratch)
                });
                match step {
                    Step::Copy => {
                        sess.wrote(index, out.len() as u64);
                        out.extend_from_slice(&piece[pos..end]);
                    }
                    Step::Drop => {}
                    Step::Replace(rec) => {
                        sess.wrote(index, out.len() as u64);
                        sess.place(made, out.len() as u64);
                        if let Err(n) = stdf::push_record(&mut out, &rec, order) {
                            sess.refuse(index, format!("the record would be {n} bytes; an STDF record holds at most {}", stdf::MAX_BODY));
                        }
                    }
                }
                pos = end;
                index += 1;
            }
        }
        Format::Atdf => {
            crate::atdf::patch(piece, &mut sess, &mut out);
            crate::atdf::fill_lines(&out, &mut sess.notes);
        }
    }
    sess.finish(out)
}

/// The notes as report entries: information, with the position in the edited file.
pub fn add_to_report(notes: &[Note], rep: &mut Report) {
    for n in notes {
        let problem = match n.action {
            Action::Deleted => "record deleted by you".to_string(),
            _ => format!("edited from {} to {}", n.old, n.new),
        };
        let spec = if n.action == Action::Deleted { "-" } else { SPEC };
        rep.add(Severity::Info, n.at, &n.record, n.field.as_deref(), spec, problem, n.action, None);
        if let Some(i) = rep.issues.last_mut() {
            i.edited = true;
        }
    }
}
