//! STDF binary framing: byte order, record headers, resynchronising after damage, and writing records back out.
//!
//! Header: REC_LEN (U*2, bytes after the header), REC_TYP (U*1), REC_SUB (U*1), STDF V4 p.6.

use crate::layout::lookup;
use crate::record::{decode, encode, Order, Rec, RunInfo};
use crate::report::{Action, Report, Severity};

pub struct Parsed {
    pub recs: Vec<Rec>,
    pub order: Order,
    /// The first record was a FAR.
    pub had_far: bool,
}

/// REC_TYP/REC_SUB the spec defines, plus the codes it reserves for image software (180, 181) and the custom range
/// (200 and above; "codes greater than 200 are available for custom applications", V4 p.6).
fn known_code(typ: u8, sub: u8) -> bool {
    lookup(typ, sub).is_some() || typ == 180 || typ == 181 || typ >= 200 || sub >= 200
}

fn rd16(d: &[u8], o: Order) -> usize {
    match o {
        Order::Le => d[0] as usize | (d[1] as usize) << 8,
        Order::Be => (d[0] as usize) << 8 | d[1] as usize,
    }
}

/// Does a run of well-formed records start at `pos`? Up to `depth` records, ending exactly at the end of the file counts.
fn chain_ok(d: &[u8], mut pos: usize, o: Order, depth: usize, strict: bool) -> bool {
    for _ in 0..depth {
        if pos == d.len() {
            return true;
        }
        if pos + 4 > d.len() {
            return false;
        }
        let len = rd16(&d[pos..], o);
        let (t, u) = (d[pos + 2], d[pos + 3]);
        let defined = lookup(t, u).is_some() || t == 180 || t == 181;
        if !(if strict { defined } else { known_code(t, u) }) || pos + 4 + len > d.len() {
            return false;
        }
        pos += 4 + len;
    }
    true
}

/// How many records in a row (up to `max`) are well formed from `pos`; reaching the end of the file counts as `max`.
fn chain_depth(d: &[u8], mut pos: usize, o: Order, max: usize) -> usize {
    for n in 0..max {
        if pos == d.len() {
            return max;
        }
        if pos + 4 > d.len() {
            return n;
        }
        let len = rd16(&d[pos..], o);
        let (t, u) = (d[pos + 2], d[pos + 3]);
        if !(lookup(t, u).is_some() || t == 180 || t == 181) || pos + 4 + len > d.len() {
            return n;
        }
        pos += 4 + len;
    }
    max
}

/// Is `pos` a believable place for a record to start? A defined record type fitting the file is believable. A custom
/// code (200 and up) is believable only when what follows it is also a defined record or the end of the file, because
/// custom codes match too much random data to stand alone.
fn boundary_ok(d: &[u8], pos: usize, o: Order) -> bool {
    if chain_ok(d, pos, o, 1, true) {
        return true;
    }
    if pos + 4 <= d.len() && known_code(d[pos + 2], d[pos + 3]) {
        let end = pos + 4 + rd16(&d[pos..], o);
        return end <= d.len() && chain_ok(d, end, o, 1, true);
    }
    false
}

/// Where the next record really starts, at or after `from`. The first offset that begins two well-formed records is
/// taken as a candidate, then any offset in the next 96 bytes that begins a longer run beats it: a few bytes of
/// ordinary data can look like one header, but rarely like four in a row.
/// Only record types the spec defines count; a custom code (200 and up) matches too much random data.
fn resync(d: &[u8], from: usize, o: Order) -> Option<usize> {
    // A header that lands on a real record boundary by chance starts a perfectly good chain, so the record it names
    // must also hold exactly its fields (an ATR 16,000 bytes long does not).
    let ok = |p: usize| chain_depth(d, p, o, 2) >= 2 && decodes_cleanly(d[p + 2], d[p + 3], &d[p + 4..p + 4 + rd16(&d[p..], o)], o);
    let first = (from..d.len().saturating_sub(3)).find(|&p| ok(p))?;
    let mut best = (first, chain_depth(d, first, o, 4));
    for q in first + 1..(first + 96).min(d.len().saturating_sub(3)) {
        if !ok(q) {
            continue;
        }
        let dq = chain_depth(d, q, o, 4);
        if dq > best.1 {
            best = (q, dq);
        }
    }
    Some(best.0)
}

fn detect_order(d: &[u8], rep: &mut Report) -> Result<(Order, bool), String> {
    if d.len() >= 6 && d[2] == 0 && d[3] == 10 {
        let o = if d[0] == 0 && d[1] == 2 {
            Some(Order::Be)
        } else if d[0] == 2 && d[1] == 0 {
            Some(Order::Le)
        } else {
            None
        };
        if let Some(o) = o {
            let cpu = d[4];
            match cpu {
                0 => return Err("CPU_TYPE 0 (DEC F/D floating point) is not supported".into()),
                1 | 2 => {
                    let want = if o == Order::Be { 1 } else { 2 };
                    if cpu != want {
                        rep.add(
                            Severity::Error,
                            Some(4),
                            "FAR",
                            Some("CPU_TYPE"),
                            "STDF V4 p.10, p.16",
                            format!("CPU_TYPE {cpu} says {} byte order but the record header is {}", name(cpu), name(want)),
                            Action::Corrected,
                            Some(format!("CPU_TYPE set to {want}")),
                        );
                    }
                }
                3..=127 => rep.add(
                    Severity::Warning,
                    Some(4),
                    "FAR",
                    Some("CPU_TYPE"),
                    "STDF V4 p.16",
                    format!("CPU_TYPE {cpu} is reserved; byte order taken from the record header"),
                    Action::Kept,
                    Some("the byte order comes from the record header, so the value is not needed to read the file".into()),
                ),
                _ => rep.add(
                    Severity::Info,
                    Some(4),
                    "FAR",
                    Some("CPU_TYPE"),
                    "STDF V4 p.16",
                    format!("CPU_TYPE {cpu} is a customer code; byte order taken from the record header"),
                    Action::Noted,
                    None,
                ),
            }
            return Ok((o, true));
        }
    }
    // No usable FAR: whichever byte order makes more records line up.
    let score = |o: Order| {
        let mut pos = 0usize;
        let mut n = 0usize;
        while pos + 4 <= d.len() && n < 64 {
            let len = rd16(&d[pos..], o);
            if !known_code(d[pos + 2], d[pos + 3]) || pos + 4 + len > d.len() {
                break;
            }
            pos += 4 + len;
            n += 1;
        }
        n
    };
    let (le, be) = (score(Order::Le), score(Order::Be));
    if le == 0 && be == 0 {
        return Err("no record header lines up in either byte order; this does not look like an STDF file".into());
    }
    if le == be {
        return Err("the byte order cannot be told from the records and there is no FAR".into());
    }
    let o = if le > be { Order::Le } else { Order::Be };
    rep.add(
        Severity::Warning,
        Some(0),
        "FAR",
        None,
        "STDF V4 p.10",
        "no FAR to give the byte order; it was inferred from how many record headers line up",
        Action::Noted,
        Some(format!("{:?}", o)),
    );
    Ok((o, false))
}

fn name(cpu: u8) -> &'static str {
    if cpu == 1 {
        "big-endian"
    } else {
        "little-endian"
    }
}

pub fn parse(d: &[u8], rep: &mut Report) -> Result<Parsed, String> {
    parse_with(d, true, rep)
}

/// `fold` leaves stretches of clean, well-paired parts in the input instead of holding their records (see [`RunInfo`]).
pub fn parse_with(d: &[u8], fold: bool, rep: &mut Report) -> Result<Parsed, String> {
    if d.len() < 4 {
        return Err("the file is shorter than one record header".into());
    }
    let (order, had_far) = detect_order(d, rep)?;
    let mut recs = crate::fold::Sink::new(fold, true, None);
    let mut pos = 0usize;
    while pos < d.len() {
        if pos + 4 > d.len() {
            rep.add(
                Severity::Error,
                Some(pos as u64),
                "-",
                None,
                "STDF V4 p.6",
                format!("{} byte(s) at the end cannot hold a record header", d.len() - pos),
                Action::Dropped,
                None,
            );
            break;
        }
        let len = rd16(&d[pos..], order);
        let (typ, sub) = (d[pos + 2], d[pos + 3]);
        let body_start = pos + 4;
        let end = body_start + len;
        let known = known_code(typ, sub);

        // The header is believable when its code is defined, it fits, and what follows it is believable too. A custom
        // code (200 and up) matches too much random data to vouch for what follows, so it needs the looser test.
        let defined = lookup(typ, sub).is_some() || typ == 180 || typ == 181;
        if known && end <= d.len() && (boundary_ok(d, end, order) || (!defined && chain_ok(d, end, order, 1, false))) {
            push(&mut recs, typ, sub, &d[body_start..end], order, pos, true, rep);
            pos = end;
            continue;
        }

        // Something is wrong here. Find where the next record really starts.
        let next = resync(d, pos + 1, order);
        match (known, next) {
            (true, Some(p)) if p >= end && end <= d.len() && decodes_cleanly(typ, sub, &d[body_start..end], order) => {
                // The record is intact; stray bytes sit between it and the next record.
                push(&mut recs, typ, sub, &d[body_start..end], order, pos, true, rep);
                rep.add(
                    Severity::Error,
                    Some(end as u64),
                    "-",
                    None,
                    "STDF V4 p.6",
                    format!("{} byte(s) between records are not a record", p - end),
                    Action::Dropped,
                    None,
                );
                pos = p;
            }
            (true, Some(p)) if p >= body_start => {
                // The code is fine; the length is not. Take the bytes up to the next record as the body.
                rep.add(
                    Severity::Error,
                    Some(pos as u64),
                    &code_name(typ, sub),
                    None,
                    "STDF V4 p.6",
                    format!("REC_LEN {len} does not reach the next record; {} byte(s) are present", p - body_start),
                    Action::Corrected,
                    Some(format!("REC_LEN set to {}", p - body_start)),
                );
                push(&mut recs, typ, sub, &d[body_start..p], order, pos, false, rep);
                pos = p;
            }
            (true, None) if end <= d.len() && decodes_cleanly(typ, sub, &d[body_start..end], order) => {
                // The record is whole; what follows it is the damaged part and is handled on the next turn.
                push(&mut recs, typ, sub, &d[body_start..end], order, pos, true, rep);
                pos = end;
            }
            (true, None) if end > d.len() || !boundary_ok(d, end, order) => {
                // Nothing follows that looks like a record: the file ends inside this one.
                let have = d.len() - body_start;
                rep.add(
                    Severity::Error,
                    Some(pos as u64),
                    &code_name(typ, sub),
                    None,
                    "STDF V4 p.6",
                    format!("REC_LEN {len} runs past the end of the file; {have} byte(s) are present"),
                    Action::Truncated,
                    Some("the bytes that are present are kept".into()),
                );
                push(&mut recs, typ, sub, &d[body_start..], order, pos, false, rep);
                pos = d.len();
            }
            (true, None) => {
                push(&mut recs, typ, sub, &d[body_start..end], order, pos, true, rep);
                pos = end;
            }
            (_, Some(p)) => {
                rep.add(
                    Severity::Error,
                    Some(pos as u64),
                    "-",
                    None,
                    "STDF V4 p.6",
                    format!("{} byte(s) are not a record (type {typ}, subtype {sub} is not defined)", p - pos),
                    Action::Dropped,
                    None,
                );
                pos = p;
            }
            (false, None) => {
                rep.add(
                    Severity::Error,
                    Some(pos as u64),
                    "-",
                    None,
                    "STDF V4 p.6",
                    format!("{} byte(s) at the end are not a record", d.len() - pos),
                    Action::Dropped,
                    None,
                );
                break;
            }
        }
    }
    Ok(Parsed { recs: recs.finish(), order, had_far })
}

/// Does this body hold exactly the fields of its record, with nothing cut off or left over?
fn decodes_cleanly(typ: u8, sub: u8, body: &[u8], order: Order) -> bool {
    let mut scratch = Report::new("", "");
    let _ = decode(typ, sub, body, order, 0, &mut scratch);
    scratch.issues.is_empty()
}

fn code_name(typ: u8, sub: u8) -> String {
    lookup(typ, sub).map(|d| d.name.to_string()).unwrap_or_else(|| format!("{typ}.{sub}"))
}

fn push(recs: &mut crate::fold::Sink, typ: u8, sub: u8, body: &[u8], order: Order, at: usize, exact: bool, rep: &mut Report) {
    if lookup(typ, sub).is_none() {
        let custom = typ >= 200 || sub >= 200;
        let reserved = typ == 180 || typ == 181;
        if !custom && !reserved {
            rep.add(Severity::Warning, Some(at as u64), &code_name(typ, sub), None, "STDF V4 p.6-7", "record type is not defined by the spec", Action::Kept, Some("the tool cannot know what the record means, so its bytes are left as written".into()));
        }
    }
    let mut rec = decode(typ, sub, body, order, at as u64, rep);
    // Check the record now, while its values are held, so that a record that passes can be packed down to its bytes.
    crate::record::complete(&mut rec, rep);
    crate::check::check_values(&mut rec, rep);
    rec.checked = true;
    if !rec.repaired && crate::check::packable(&rec) {
        rec.pack(body);
    }
    recs.add(rec, at, at + 4 + body.len(), exact);
}

/// Read the records of a stretch kept in the input, one at a time.
pub fn for_each_in_run(data: &[u8], order: Order, run: &RunInfo, mut f: impl FnMut(Rec)) {
    let mut pos = run.start;
    while pos + 4 <= run.end {
        let len = rd16(&data[pos..], order);
        let (typ, sub) = (data[pos + 2], data[pos + 3]);
        let mut scratch = Report::new("", "");
        let rec = decode(typ, sub, &data[pos + 4..pos + 4 + len], order, pos as u64, &mut scratch);
        f(rec);
        pos += 4 + len;
    }
}

/// Serialise records in the given byte order. `data` is the input the records were read from: stretches of records that
/// were left in it are copied back as they are.
pub fn write(recs: &[Rec], order: Order, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for r in recs {
        if let Some(run) = &r.run {
            if run.atdf.is_none() {
                out.extend_from_slice(&data[run.start..run.end]);
            } else {
                // A stretch read from ATDF text: its records are read again and written in binary.
                run.for_each(data, order, |x| push_record(&mut out, &x, order));
            }
            continue;
        }
        push_record(&mut out, r, order);
    }
    out
}

pub(crate) fn push_record(out: &mut Vec<u8>, r: &Rec, order: Order) {
    {
        let body = encode(r, order);
        let len = body.len().min(65535);
        match order {
            Order::Le => out.extend_from_slice(&[len as u8, (len >> 8) as u8]),
            Order::Be => out.extend_from_slice(&[(len >> 8) as u8, len as u8]),
        }
        out.push(r.typ);
        out.push(r.sub);
        out.extend_from_slice(&body[..len]);
    }
}
