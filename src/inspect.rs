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

fn show(v: &Val, ty: Ty) -> String {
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

/// `count` records starting at `from`, as `{"total":N,"records":[...]}`.
pub fn records_json(recs: &[Rec], data: &[u8], order: Order, issues: &[Issue], from: usize, count: usize) -> String {
    // What the tool did to which field, found from the report by record position.
    let mut field_marks: HashMap<(u64, &str, &str), Action> = HashMap::new();
    let mut rec_marks: HashMap<(u64, &str), Action> = HashMap::new();
    for i in issues {
        let Some(at) = i.at else { continue };
        if !i.action.changes_file() {
            continue;
        }
        match &i.field {
            Some(f) => {
                field_marks.insert((at, i.rec.as_str(), f.as_str()), i.action);
            }
            None => {
                rec_marks.insert((at, i.rec.as_str()), i.action);
            }
        }
    }
    let total: u64 = recs.iter().map(|r| r.count()).sum();
    let mut o = String::new();
    let _ = write!(o, "{{\"total\":{total},\"records\":[");
    let mut n = 0usize; // index of the next record in the whole list, runs expanded
    let mut first = true;
    for r in recs {
        if n >= from + count {
            break;
        }
        let c = r.count() as usize;
        if n + c <= from {
            n += c;
            continue;
        }
        if let Some(run) = &r.run {
            run.for_each(data, order, |x| {
                if n >= from && n < from + count {
                    one(&mut o, &x, n, &mut first, &field_marks, &rec_marks);
                }
                n += 1;
            });
        } else {
            one(&mut o, &r.unpacked(order), n, &mut first, &field_marks, &rec_marks);
            n += 1;
        }
    }
    o.push_str("]}");
    o
}

fn one(o: &mut String, r: &Rec, n: usize, first: &mut bool, field_marks: &HashMap<(u64, &str, &str), Action>, rec_marks: &HashMap<(u64, &str), Action>) {
    {
        if !*first {
            o.push(',');
        }
        *first = false;
        let name = r.name();
        let _ = write!(o, "{{\"i\":{n},\"name\":{},\"at\":{},\"synth\":{}", jstr(&name), r.at, r.synthesised);
        if !r.synthesised {
            if let Some(a) = rec_marks.get(&(r.at, name.as_str())) {
                let _ = write!(o, ",\"mark\":{}", jstr(a.label()));
            }
        }
        if r.fields.is_empty() {
            let _ = write!(o, ",\"raw\":{}", jstr(&format!("{} bytes, not decoded", r.raw.len())));
            o.push('}');
            return;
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
                    }
                }
            }
            if let Some(a) = field_marks.get(&(r.at, name.as_str(), f.name)) {
                if !r.synthesised {
                    let _ = write!(o, ",\"mark\":{}", jstr(a.label()));
                }
            }
            o.push('}');
        }
        o.push_str("]}");
    }
}
