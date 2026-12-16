//! The records of a repaired file as JSON, for a viewer: each field's value as text, and which values the tool wrote
//! (placeholders, defaults, corrections) so they cannot be mistaken for measurements.

use crate::layout::{Miss, Ty};
use crate::record::{missing_val, Order, Rec, Val};
use crate::report::{jstr, Action, Issue};
use std::collections::HashMap;
use std::fmt::Write;

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02X}")).collect()
}

fn text(b: &[u8]) -> String {
    b.iter().map(|&c| if c == b'\t' || (0x20..0x7f).contains(&c) || c >= 0xa0 { c as char } else { '\u{fffd}' }).collect()
}

fn real(x: f64, ty: Ty) -> String {
    if ty == Ty::R4 {
        format!("{}", x as f32)
    } else {
        format!("{x}")
    }
}

pub(crate) fn show(v: &Val, ty: Ty) -> String {
    match v {
        Val::U(x) => x.to_string(),
        Val::I(x) => x.to_string(),
        Val::R(x) => real(*x, ty),
        Val::C(b) => text(b),
        Val::B(b) => format!("0x{}", hex(b)),
        Val::D(bits, b) => format!("{bits} bits, 0x{}", hex(b)),
        Val::Arr(a) => format!("[{}]", a.iter().map(|e| show(e, ty)).collect::<Vec<_>>().join(", ")),
        Val::Raw(b) => format!("0x{}", hex(b)),
    }
}

/// A value or record the tool or the person editing wrote, found by the record's position in its file.
#[derive(Clone, Debug)]
pub struct Mark {
    pub index: usize,
    pub rec: String,
    pub field: Option<String>,
    pub action: Action,
}

/// Find the records at the given positions in the file the records were read from. `wanted` holds (position, record name);
/// the answer pairs the place in `wanted` with the record's index in `recs`.
pub fn resolve(recs: &[Rec], data: &[u8], order: Order, wanted: &[(u64, String)]) -> Vec<(usize, usize)> {
    let mut by_at: HashMap<u64, Vec<usize>> = HashMap::new();
    for (k, w) in wanted.iter().enumerate() {
        by_at.entry(w.0).or_default().push(k);
    }
    let mut ats: Vec<u64> = by_at.keys().copied().collect();
    ats.sort_unstable();
    let found = |n: usize, at: u64, name: &str, out: &mut Vec<(usize, usize)>| {
        for &k in by_at.get(&at).into_iter().flatten().filter(|&&k| wanted[k].1 == name) {
            out.push((k, n));
        }
    };
    let mut out = Vec::new();
    let mut n = 0usize;
    for r in recs {
        if let Some(run) = &r.run {
            // Only a stretch that covers a wanted position needs reading.
            let i = ats.partition_point(|&a| a < run.first_at);
            if ats.get(i).map(|&a| a <= run.last_at).unwrap_or(false) {
                let base = n;
                let mut k = 0usize;
                run.for_each(data, order, |x| {
                    found(base + k, x.at, &x.name(), &mut out);
                    k += 1;
                });
            }
        } else if !r.synthesised {
            found(n, r.at, &r.name(), &mut out);
        }
        n += r.count() as usize;
    }
    out
}

/// The marks, and the record of each issue, for a file that was just repaired: issues are matched to records by the
/// position in the input they name. `links` pairs an issue's place in `issues` with its record's index.
pub fn index_issues(recs: &[Rec], data: &[u8], order: Order, issues: &[Issue]) -> (Vec<Mark>, Vec<(usize, usize)>) {
    let mut ids = Vec::new();
    let mut wanted = Vec::new();
    for (k, i) in issues.iter().enumerate() {
        if let Some(at) = i.at {
            ids.push(k);
            wanted.push((at, i.rec.clone()));
        }
    }
    let mut marks = Vec::new();
    let mut links = Vec::new();
    for (w, idx) in resolve(recs, data, order, &wanted) {
        let i = &issues[ids[w]];
        links.push((ids[w], idx));
        if i.action.changes_file() {
            marks.push(Mark { index: idx, rec: i.rec.clone(), field: i.field.clone(), action: i.action });
        }
    }
    (marks, links)
}

/// What each record is written out with.
#[derive(Clone, Copy)]
pub struct Shape {
    /// Each field also says what it accepts (`h`) and, if it cannot be edited, why (`ro`).
    pub edit: bool,
    /// The fields are the ATDF ones, for the records ATDF has a form for.
    pub atdf: bool,
}

/// `count` records starting at `from`, as `{"total":N,"records":[...]}`.
pub fn records_json(recs: &[Rec], data: &[u8], order: Order, marks: &[Mark], from: usize, count: usize, shape: Shape) -> String {
    let total: u64 = recs.iter().map(|r| r.count()).sum();
    list_json(recs, data, order, marks, shape, |n| n >= from && n < from + count, from + count, &format!("\"total\":{total}"), &|lo, hi| lo < from + count && hi > from)
}

/// The records at the given positions (sorted), as `{"total":N,"records":[...]}` with N the number of positions.
pub fn records_at_json(recs: &[Rec], data: &[u8], order: Order, marks: &[Mark], idx: &[u32], shape: Shape) -> String {
    let stop = idx.last().map(|&x| x as usize + 1).unwrap_or(0);
    // Does any wanted position lie in [lo, hi)?
    let any = |lo: usize, hi: usize| {
        let k = idx.partition_point(|&x| (x as usize) < lo);
        idx.get(k).map(|&x| (x as usize) < hi).unwrap_or(false)
    };
    list_json(recs, data, order, marks, shape, |n| idx.binary_search(&(n as u32)).is_ok(), stop, &format!("\"total\":{}", idx.len()), &any)
}

/// Writes the records for which `want` holds. Stretches that hold none of them (`any` says) are not read.
fn list_json(recs: &[Rec], data: &[u8], order: Order, marks: &[Mark], shape: Shape, want: impl Fn(usize) -> bool, stop: usize, head: &str, any: &dyn Fn(usize, usize) -> bool) -> String {
    let mut by_idx: HashMap<usize, Vec<&Mark>> = HashMap::new();
    for m in marks {
        by_idx.entry(m.index).or_default().push(m);
    }
    let (field_marks, rec_marks) = (&by_idx, &by_idx);
    let mut o = String::new();
    let _ = write!(o, "{{{head},\"records\":[");
    let mut n = 0usize; // index of the next record in the whole list, runs expanded
    let mut first = true;
    for r in recs {
        if n >= stop {
            break;
        }
        let c = r.count() as usize;
        if !any(n, n + c) {
            n += c;
            continue;
        }
        if let Some(run) = &r.run {
            run.for_each(data, order, |x| {
                if want(n) {
                    one(&mut o, &x, n, &mut first, field_marks, rec_marks, shape);
                }
                n += 1;
            });
        } else {
            if want(n) {
                one(&mut o, &r.unpacked(order), n, &mut first, field_marks, rec_marks, shape);
            }
            n += 1;
        }
    }
    o.push_str("]}");
    o
}

// ---- searching ------------------------------------------------------------------------------------------------

/// What a search asks for: a record type, and text that must appear in a field name or value, or `FIELD=text`.
pub struct Query {
    /// Match ATDF names and texts, for the records ATDF has a form for.
    atdf: bool,
    kind: Option<String>,
    field: Option<String>,
    text: String,
}

impl Query {
    pub fn new(kind: &str, text: &str, atdf: bool) -> Query {
        let t = text.trim();
        let (field, text) = match t.split_once('=') {
            // ATDF names hold spaces, such as "Pass/Fail Code".
            Some((f, v)) if !f.trim().is_empty() && (atdf || !f.contains(char::is_whitespace)) => (Some(f.trim().to_ascii_lowercase()), v.trim()),
            _ => (None, t),
        };
        Query { atdf, kind: if kind.is_empty() { None } else { Some(kind.to_string()) }, field, text: text.to_lowercase() }
    }

    /// The text a field shows, for matching: its value, and for a date or a flag byte what is shown next to it.
    fn value_text(f: &crate::layout::Field, v: &Val, rec: &Rec) -> String {
        let elem = f.array.map(|(t, _)| t).unwrap_or(f.ty);
        let mut s = show(v, elem);
        if let (true, Val::U(t)) = (crate::time::is_time(f), v) {
            s.push(' ');
            s.push_str(&crate::time::show(*t));
        }
        if let (Some(table), Val::B(b)) = (crate::flags::bits(rec.kind(), f.name), v) {
            if let Some(&x) = b.first() {
                s.push(' ');
                s.push_str(&crate::flags::describe(table, x));
            }
        }
        s.to_lowercase()
    }

    pub fn matches(&self, r: &Rec) -> bool {
        if let Some(k) = &self.kind {
            if r.name() != *k {
                return false;
            }
        }
        if self.text.is_empty() && self.field.is_none() {
            return true;
        }
        if self.field.is_none() && r.name().to_lowercase().contains(&self.text) {
            return true;
        }
        if self.atdf && crate::atdf::has_form(r) {
            let texts = crate::atdf_view::texts(r);
            return crate::atdf_view::layout(r.kind()).iter().zip(&texts).any(|(x, t)| {
                let value = !t.is_empty() && t.to_lowercase().contains(&self.text);
                match &self.field {
                    // The STDF name of a field finds it too.
                    Some(name) => value && (x.name.eq_ignore_ascii_case(name) || crate::atdf_view::stdf_names(x).iter().any(|s| s.eq_ignore_ascii_case(name))),
                    None => !t.is_empty() && (value || x.name.to_lowercase().contains(&self.text)),
                }
            });
        }
        for (i, f) in r.fields.iter().enumerate() {
            let Some(v) = r.vals.get(i).and_then(|v| v.as_ref()) else { continue };
            if f.optional() && f.array.is_none() && f.miss != crate::layout::Miss::Bit && *v == crate::record::missing_val(f) {
                continue;
            }
            match &self.field {
                Some(name) => {
                    if f.name.eq_ignore_ascii_case(name) && Self::value_text(f, v, r).contains(&self.text) {
                        return true;
                    }
                }
                None => {
                    if f.name.to_lowercase().contains(&self.text) || Self::value_text(f, v, r).contains(&self.text) {
                        return true;
                    }
                }
            }
        }
        false
    }
}

/// Positions (in the whole list, runs expanded) of the records that match, up to `limit`; and whether there were more.
pub fn search(recs: &[Rec], data: &[u8], order: Order, q: &Query, limit: usize) -> (Vec<u32>, bool) {
    let mut out: Vec<u32> = Vec::new();
    let mut capped = false;
    let mut n = 0usize;
    'all: for r in recs {
        if let Some(run) = &r.run {
            let mut stop = false;
            run.for_each(data, order, |x| {
                if !stop && q.matches(&x) {
                    if out.len() >= limit {
                        capped = true;
                        stop = true;
                    } else {
                        out.push(n as u32);
                    }
                }
                n += 1;
            });
            if capped {
                break 'all;
            }
        } else {
            if q.matches(&r.unpacked(order)) {
                if out.len() >= limit {
                    capped = true;
                    break 'all;
                }
                out.push(n as u32);
            }
            n += 1;
        }
    }
    (out, capped)
}

/// The record types in the list and how many records each has, in the order they first appear.
pub fn record_types(recs: &[Rec], data: &[u8], order: Order) -> Vec<(String, u64)> {
    let mut out: Vec<(String, u64)> = Vec::new();
    let mut add = |name: String| match out.iter_mut().find(|(n, _)| *n == name) {
        Some(e) => e.1 += 1,
        None => out.push((name, 1)),
    };
    for r in recs {
        match &r.run {
            Some(run) => run.for_each(data, order, |x| add(x.name())),
            None => add(r.name()),
        }
    }
    out
}

fn one(o: &mut String, r: &Rec, n: usize, first: &mut bool, field_marks: &HashMap<usize, Vec<&Mark>>, rec_marks: &HashMap<usize, Vec<&Mark>>, shape: Shape) {
    {
        if !*first {
            o.push(',');
        }
        *first = false;
        let name = r.name();
        let _ = write!(o, "{{\"i\":{n},\"name\":{},\"at\":{},\"synth\":{}", jstr(&name), r.at, r.synthesised);
        if !r.synthesised {
            if let Some(m) = rec_marks.get(&n).and_then(|v| v.iter().find(|m| m.field.is_none())) {
                let _ = write!(o, ",\"mark\":{}", jstr(m.action.label()));
            }
        }
        if r.fields.is_empty() {
            let _ = write!(o, ",\"raw\":{}", jstr(&format!("{} bytes, not decoded", r.raw.len())));
            o.push('}');
            return;
        }
        if shape.atdf {
            if crate::atdf::has_form(r) {
                atdf_fields(o, r, field_marks.get(&n), shape.edit);
                return;
            }
            o.push_str(",\"noatdf\":true");
        }
        o.push_str(",\"fields\":[");
        for (k, f) in r.fields.iter().enumerate() {
            if k > 0 {
                o.push(',');
            }
            let _ = write!(o, "{{\"n\":{}", jstr(f.name));
            match &r.vals[k] {
                None => o.push_str(",\"v\":null,\"omitted\":true"),
                Some(v) => {
                    let elem = f.array.map(|(t, _)| t).unwrap_or(f.ty);
                    let missing = f.optional() && f.array.is_none() && f.miss != Miss::Bit && *v == missing_val(f);
                    if missing {
                        o.push_str(",\"v\":null,\"missing\":true");
                    } else {
                        let _ = write!(o, ",\"v\":{}", jstr(&show(v, elem)));
                        if let (Some(table), Val::B(bytes)) = (crate::flags::bits(r.kind(), f.name), v) {
                            if let Some(&x) = bytes.first() {
                                let _ = write!(o, ",\"d\":{}", jstr(&crate::flags::describe(table, x)));
                            }
                        }
                        if let (true, Val::U(t)) = (crate::time::is_time(f), v) {
                            if *t != 0 {
                                let _ = write!(o, ",\"t\":{}", jstr(&crate::time::show(*t)));
                            }
                        }
                    }
                }
            }
            let alias = crate::atdf_view::atdf_names(r.kind(), f.name);
            names(o, &alias);
            if let Some(m) = field_marks.get(&n).and_then(|v| v.iter().find(|m| m.field.as_deref().is_some_and(|x| x == f.name || alias.contains(&x)))) {
                if !r.synthesised {
                    let _ = write!(o, ",\"mark\":{}", jstr(m.action.label()));
                }
            }
            if shape.edit {
                if let Some(why) = crate::edit::read_only(r, f) {
                    let _ = write!(o, ",\"ro\":{}", jstr(why));
                } else {
                    let _ = write!(o, ",\"h\":{},\"opt\":{}", jstr(&crate::edit::hint(f)), f.optional());
                    if let Some(table) = crate::flags::bits(r.kind(), f.name) {
                        let _ = write!(o, ",\"bits\":{}", crate::flags::json(table));
                    }
                }
            }
            o.push('}');
        }
        o.push_str("]}");
    }
}

fn names(o: &mut String, alias: &[&str]) {
    if !alias.is_empty() {
        let _ = write!(o, ",\"alias\":[{}]", alias.iter().map(|a| jstr(a)).collect::<Vec<_>>().join(","));
    }
}

/// The record's ATDF fields, closing the record's object. A blank field is a missing one.
fn atdf_fields(o: &mut String, r: &Rec, marks: Option<&Vec<&Mark>>, edit: bool) {
    let texts = crate::atdf_view::texts(r);
    o.push_str(",\"atdf\":true,\"fields\":[");
    for (k, x) in crate::atdf_view::layout(r.kind()).iter().enumerate() {
        if k > 0 {
            o.push(',');
        }
        let _ = write!(o, "{{\"n\":{}", jstr(x.name));
        if texts[k].is_empty() {
            o.push_str(",\"v\":null,\"missing\":true");
        } else {
            let _ = write!(o, ",\"v\":{}", jstr(&text(&texts[k].chars().map(|c| c as u32 as u8).collect::<Vec<_>>())));
        }
        let alias = crate::atdf_view::stdf_names(x);
        names(o, &alias);
        // An issue names the field as ATDF does, or, from the value checks, as STDF does.
        if let Some(m) = marks.and_then(|v| v.iter().find(|m| m.field.as_deref().is_some_and(|f| f == x.name || alias.contains(&f)))) {
            if !r.synthesised {
                let _ = write!(o, ",\"mark\":{}", jstr(m.action.label()));
            }
        }
        if edit {
            match crate::atdf_view::read_only(r, x) {
                Some(why) => {
                    let _ = write!(o, ",\"ro\":{}", jstr(why));
                }
                None => {
                    let _ = write!(o, ",\"h\":{}", jstr(x.hint));
                }
            }
        }
        o.push('}');
    }
    o.push_str("]}");
}
