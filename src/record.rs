//! Decoded STDF records: reading a record body field by field, completing what is missing, and writing it back.
//!
//! Defects found while reading are written to the [`Report`]; a decoded record is always writable.

use crate::layout::{fields_of, lookup, Field, Miss, RecDef, Ty};
use crate::report::{Action, Report, Severity};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Le,
    Be,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    U(u64),
    I(i64),
    R(f64),
    /// C1, Cn, Sn: the bytes, without a length prefix.
    C(Vec<u8>),
    /// B1 (one byte) and Bn (payload without the count byte).
    B(Vec<u8>),
    /// Dn: bit count and the bytes holding them.
    D(u32, Vec<u8>),
    /// An array; N1 elements are `U`.
    Arr(Vec<Val>),
    /// GDR: the typed field list after FLD_CNT, kept as bytes.
    Raw(Vec<u8>),
}

impl Val {
    pub fn as_u(&self) -> Option<u64> {
        match self {
            Val::U(v) => Some(*v),
            Val::B(b) if b.len() == 1 => Some(b[0] as u64),
            Val::I(v) if *v >= 0 => Some(*v as u64),
            _ => None,
        }
    }
    pub fn as_i(&self) -> Option<i64> {
        match self {
            Val::I(v) => Some(*v),
            Val::U(v) => Some(*v as i64),
            _ => None,
        }
    }
    pub fn as_c(&self) -> Option<&[u8]> {
        match self {
            Val::C(v) => Some(v),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Rec {
    pub typ: u8,
    pub sub: u8,
    pub def: Option<&'static RecDef>,
    pub fields: &'static [Field],
    /// One slot per field; `None` is an omitted trailing field.
    pub vals: Vec<Option<Val>>,
    /// Body bytes for records that are framed but not decoded.
    pub raw: Vec<u8>,
    /// Byte offset of the record header in the input (0 for synthesised records).
    pub at: u64,
    /// The record was created by this tool.
    pub synthesised: bool,
    /// A value in the record was changed, defaulted or dropped.
    pub repaired: bool,
    /// Marked for removal by a repair step; removed before the file is written.
    pub dead: bool,
    /// The values are not held: `raw` has the record body and `site` its head and site. See [`Rec::unpacked`].
    pub packed: bool,
    /// `complete` and `check_values` have already run on this record.
    pub checked: bool,
    /// HEAD_NUM and SITE_NUM, kept when the values are packed away.
    pub site: Option<(u64, u64)>,
    /// A PTR that only carries default values for later ones (TEST_FLG bit 4), kept when the values are packed away.
    pub default_only: bool,
    /// A stretch of records that were left in the input instead of being held; see [`RunInfo`].
    pub run: Option<Box<RunInfo>>,
}

/// Records that sit one after another in the input and pass every check: whole parts (PIR, test records, PRR) that are
/// opened and closed in order. Holding each one would cost many times the file's size, so the stretch is kept as the byte
/// range it covers, and its records are read again from the input when they are written or shown.
#[derive(Clone, Debug, Default)]
pub struct RunInfo {
    pub start: usize,
    pub end: usize,
    pub records: u64,
    /// How many PRRs the stretch holds for each (head, site).
    pub prrs: Vec<((u64, u64), u64)>,
    /// The `at` of the stretch's first record (a byte offset for STDF, a line number for ATDF).
    pub first_at: u64,
    /// The `at` of the stretch's last record.
    pub last_at: u64,
    /// For ATDF: the field separator and whether the data is scaled, as they were when the stretch was read.
    pub atdf: Option<(char, bool)>,
}

impl RunInfo {
    /// Read the records of the stretch from the input again, one at a time.
    pub fn for_each(&self, data: &[u8], order: Order, f: impl FnMut(Rec)) {
        match self.atdf {
            Some(_) => crate::atdf::for_each_in_run(data, self, f),
            None => crate::stdf::for_each_in_run(data, order, self, f),
        }
    }
}

impl Rec {
    /// A stand-in for a stretch of records in the input.
    pub fn run(info: RunInfo) -> Rec {
        Rec { typ: 255, sub: 255, def: None, fields: &[], vals: Vec::new(), raw: Vec::new(), at: info.first_at, synthesised: false, repaired: false, dead: false, packed: false, checked: true, site: None, default_only: false, run: Some(Box::new(info)) }
    }

    /// PRRs held in this record, per (head, site): one for a PRR, the stretch's tallies for a run.
    pub fn prr_tally(&self) -> Vec<((u64, u64), u64)> {
        if let Some(r) = &self.run {
            return r.prrs.clone();
        }
        if self.is("PRR") {
            return vec![(self.site_key(), 1)];
        }
        Vec::new()
    }

    /// How many records this one stands for.
    pub fn count(&self) -> u64 {
        self.run.as_ref().map(|r| r.records).unwrap_or(1)
    }
}

impl Rec {
    pub fn name(&self) -> String {
        match self.def {
            Some(d) => d.name.to_string(),
            None => format!("{}.{}", self.typ, self.sub),
        }
    }

    /// The record type's name, or "" when the type is not defined.
    pub fn kind(&self) -> &'static str {
        self.def.map(|d| d.name).unwrap_or("")
    }

    pub fn is(&self, name: &str) -> bool {
        self.def.map(|d| d.name == name).unwrap_or(false)
    }

    /// HEAD_NUM and SITE_NUM, also for a packed record.
    pub fn site_key(&self) -> (u64, u64) {
        self.site.unwrap_or_else(|| (self.u("HEAD_NUM").unwrap_or(0), self.u("SITE_NUM").unwrap_or(0)))
    }

    /// A PTR that carries only default values (TEST_FLG bit 4), also for a packed record.
    pub fn is_default_only(&self) -> bool {
        if self.packed {
            return self.default_only;
        }
        self.is("PTR") && self.u("TEST_FLG").map(|f| f & 0x10 != 0).unwrap_or(false)
    }

    /// Keep the record as its bytes only. Most records of a large file are test results that pass every check unchanged;
    /// holding their decoded values would cost about 20 times the file size.
    pub fn pack(&mut self, body: &[u8]) {
        self.site = Some((self.u("HEAD_NUM").unwrap_or(0), self.u("SITE_NUM").unwrap_or(0)));
        self.default_only = self.is("PTR") && self.u("TEST_FLG").map(|f| f & 0x10 != 0).unwrap_or(false);
        self.raw = body.to_vec();
        self.vals = Vec::new();
        self.packed = true;
    }

    /// The record with its values, decoded again from the bytes when it is packed.
    pub fn unpacked(&self, order: Order) -> std::borrow::Cow<'_, Rec> {
        if !self.packed {
            return std::borrow::Cow::Borrowed(self);
        }
        let mut scratch = Report::new("", "");
        let mut r = decode(self.typ, self.sub, &self.raw, order, self.at, &mut scratch);
        r.synthesised = self.synthesised;
        std::borrow::Cow::Owned(r)
    }

    /// The record for a file written in `to`, from a file read in `from`. Packed values are decoded, and the typed
    /// fields of a GDR are turned round, so that nothing is copied in the other byte order. `None` for a record whose
    /// layout is unknown, whose bytes cannot be turned round.
    pub fn in_order(&self, from: Order, to: Order) -> Option<Rec> {
        if from == to {
            return Some(self.clone());
        }
        if self.def.is_none() || self.fields.is_empty() {
            return None;
        }
        let mut r = self.unpacked(from).into_owned();
        if r.is("GDR") {
            if let (Some(cnt), Some(Val::Raw(b))) = (r.u("FLD_CNT"), r.get("GEN_DATA").cloned()) {
                r.set("GEN_DATA", Val::Raw(gdr_swap(&b, from, cnt as usize)));
            }
        }
        Some(r)
    }

    pub fn idx(&self, field: &str) -> Option<usize> {
        self.fields.iter().position(|f| f.name == field)
    }

    pub fn get(&self, field: &str) -> Option<&Val> {
        self.idx(field).and_then(|i| self.vals[i].as_ref())
    }

    pub fn u(&self, field: &str) -> Option<u64> {
        self.get(field).and_then(|v| v.as_u())
    }

    pub fn i(&self, field: &str) -> Option<i64> {
        self.get(field).and_then(|v| v.as_i())
    }

    pub fn c(&self, field: &str) -> Option<&[u8]> {
        self.get(field).and_then(|v| v.as_c())
    }

    pub fn set(&mut self, field: &str, v: Val) {
        if let Some(i) = self.idx(field) {
            self.vals[i] = Some(v);
        }
    }

    /// A new record with every required field filled by its placeholder.
    pub fn blank(def: &'static RecDef) -> Rec {
        let fields = fields_of(def);
        let n = fields.len();
        let mut r = Rec {
            typ: def.typ,
            sub: def.sub,
            def: Some(def),
            fields,
            vals: vec![None; n],
            raw: Vec::new(),
            at: 0,
            synthesised: true,
            repaired: false,
            dead: false,
            packed: false,
            checked: false,
            site: None,
            default_only: false,
            run: None,
        };
        for i in 0..n {
            if !r.fields[i].optional() {
                r.vals[i] = Some(placeholder(def.name, &r.fields[i]).0);
            }
        }
        r
    }
}

struct Cur<'a> {
    b: &'a [u8],
    pos: usize,
    order: Order,
}

impl<'a> Cur<'a> {
    fn left(&self) -> usize {
        self.b.len() - self.pos
    }
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.left() < n {
            return None;
        }
        let s = &self.b[self.pos..self.pos + n];
        self.pos += n;
        Some(s)
    }
    fn uint(&mut self, n: usize) -> Option<u64> {
        let s = self.take(n)?;
        let mut v = 0u64;
        match self.order {
            Order::Le => {
                for (i, b) in s.iter().enumerate() {
                    v |= (*b as u64) << (8 * i);
                }
            }
            Order::Be => {
                for b in s {
                    v = (v << 8) | *b as u64;
                }
            }
        }
        Some(v)
    }
}

/// A field cut short by the end of the record: what could be kept of it, and a description.
struct Short {
    partial: Option<Val>,
    why: String,
}

fn width(t: Ty) -> usize {
    match t {
        Ty::U1 | Ty::I1 | Ty::C1 | Ty::B1 => 1,
        Ty::U2 | Ty::I2 => 2,
        Ty::U4 | Ty::I4 | Ty::R4 => 4,
        Ty::U8 | Ty::R8 => 8,
        _ => 0,
    }
}

fn sign_extend(v: u64, bytes: usize) -> i64 {
    let shift = 64 - 8 * bytes as u32;
    ((v << shift) as i64) >> shift
}

fn read_scalar(c: &mut Cur, t: Ty) -> Result<Val, Short> {
    let need = |c: &Cur, n: usize| -> Short { Short { partial: None, why: format!("needs {n} bytes, {} left", c.left()) } };
    match t {
        Ty::U1 | Ty::U2 | Ty::U4 | Ty::U8 => {
            let w = width(t);
            c.uint(w).map(Val::U).ok_or_else(|| need(c, w))
        }
        Ty::I1 | Ty::I2 | Ty::I4 => {
            let w = width(t);
            c.uint(w).map(|v| Val::I(sign_extend(v, w))).ok_or_else(|| need(c, w))
        }
        Ty::R4 => match c.uint(4) {
            Some(v) => Ok(Val::R(f32::from_bits(v as u32) as f64)),
            None => Err(need(c, 4)),
        },
        Ty::R8 => match c.uint(8) {
            Some(v) => Ok(Val::R(f64::from_bits(v))),
            None => Err(need(c, 8)),
        },
        Ty::C1 => c.take(1).map(|s| Val::C(s.to_vec())).ok_or_else(|| need(c, 1)),
        Ty::B1 => c.take(1).map(|s| Val::B(s.to_vec())).ok_or_else(|| need(c, 1)),
        Ty::Cn | Ty::Bn | Ty::Sn => {
            let lw = if t == Ty::Sn { 2 } else { 1 };
            let n = c.uint(lw).ok_or_else(|| need(c, lw))? as usize;
            let mk = |s: &[u8]| if t == Ty::Bn { Val::B(s.to_vec()) } else { Val::C(s.to_vec()) };
            match c.take(n) {
                Some(s) => Ok(mk(s)),
                None => {
                    let have = c.left();
                    let s = c.take(have).unwrap_or(&[]);
                    Err(Short { partial: Some(mk(s)), why: format!("length byte says {n}, {have} bytes left") })
                }
            }
        }
        Ty::Dn => {
            let bits = c.uint(2).ok_or_else(|| need(c, 2))? as u32;
            let n = bits.div_ceil(8) as usize;
            match c.take(n) {
                Some(s) => Ok(Val::D(bits, s.to_vec())),
                None => {
                    let have = c.left();
                    let s = c.take(have).unwrap_or(&[]).to_vec();
                    Err(Short { partial: Some(Val::D((have * 8) as u32, s)), why: format!("bit count says {bits}, {have} bytes left") })
                }
            }
        }
        Ty::N1 | Ty::Vn => unreachable!("not a scalar"),
    }
}

fn read_array(c: &mut Cur, elem: Ty, count: usize) -> Result<Val, Short> {
    if elem == Ty::N1 {
        let n = count.div_ceil(2);
        return match c.take(n) {
            Some(s) => {
                let mut v = Vec::with_capacity(count);
                for i in 0..count {
                    let b = s[i / 2];
                    v.push(Val::U(if i % 2 == 0 { b & 0x0F } else { b >> 4 } as u64));
                }
                Ok(Val::Arr(v))
            }
            None => {
                let have = c.left();
                let s = c.take(have).unwrap_or(&[]);
                let mut v = Vec::new();
                for b in s {
                    v.push(Val::U((b & 0x0F) as u64));
                    v.push(Val::U((b >> 4) as u64));
                }
                Err(Short { partial: Some(Val::Arr(v)), why: format!("count says {count} nibbles, {have} bytes left") })
            }
        };
    }
    let mut v = Vec::new();
    for i in 0..count {
        match read_scalar(c, elem) {
            Ok(x) => v.push(x),
            Err(s) => {
                if let Some(p) = s.partial {
                    v.push(p);
                }
                return Err(Short { partial: Some(Val::Arr(v)), why: format!("count says {count} elements, {i} complete ({})", s.why) });
            }
        }
    }
    Ok(Val::Arr(v))
}

/// How many typed GDR fields parse cleanly from `b`, and how many bytes they cover (V4 p.62: a code byte, then the data).
pub fn gdr_walk(b: &[u8], order: Order, count: usize) -> (usize, usize) {
    let mut c = Cur { b, pos: 0, order };
    let mut good = 0;
    let mut good_end = 0;
    for _ in 0..count {
        let Some(code) = c.take(1).map(|s| s[0]) else { break };
        let ok = match code {
            0 => true,
            1 | 4 => c.take(1).is_some(),
            2 | 5 => c.take(2).is_some(),
            3 | 6 | 7 => c.take(4).is_some(),
            8 => c.take(8).is_some(),
            10 | 11 => match c.take(1) {
                Some(n) => c.take(n[0] as usize).is_some(),
                None => false,
            },
            12 => match c.uint(2) {
                Some(bits) => c.take((bits as usize).div_ceil(8)).is_some(),
                None => false,
            },
            13 => c.take(1).is_some(),
            _ => false,
        };
        if !ok {
            break;
        }
        good += 1;
        good_end = c.pos;
    }
    (good, good_end)
}

/// GDR data read in `from` with each number turned round for the other byte order. Bytes after the last field that
/// parses are kept as they are.
pub fn gdr_swap(b: &[u8], from: Order, count: usize) -> Vec<u8> {
    let mut out = b.to_vec();
    let mut c = Cur { b, pos: 0, order: from };
    for _ in 0..count {
        let Some(code) = c.take(1).map(|s| s[0]) else { break };
        let width = match code {
            0 => 0,
            1 | 4 | 13 => 1,
            2 | 5 => 2,
            3 | 6 | 7 => 4,
            8 => 8,
            10 | 11 => match c.take(1) {
                Some(n) => {
                    if c.take(n[0] as usize).is_none() {
                        break;
                    }
                    continue;
                }
                None => break,
            },
            12 => {
                let at = c.pos;
                let Some(bits) = c.uint(2) else { break };
                out[at..at + 2].reverse();
                if c.take((bits as usize).div_ceil(8)).is_none() {
                    break;
                }
                continue;
            }
            _ => break,
        };
        let at = c.pos;
        if c.take(width).is_none() {
            break;
        }
        out[at..at + width].reverse();
    }
    out
}

fn rd(rep: &mut Report, at: u64, rec: &RecDef, field: Option<&str>, sev: Severity, problem: String, act: Action, detail: Option<String>) {
    rep.add(sev, Some(at), rec.name, field, rec.spec, problem, act, detail);
}

/// Decode a record body. Anything short, long or inconsistent is reported and repaired so the result is writable.
pub fn decode(typ: u8, sub: u8, body: &[u8], order: Order, at: u64, rep: &mut Report) -> Rec {
    let def = lookup(typ, sub);
    let layout = def.and_then(|d| d.fields);
    let Some(spec) = layout else {
        return Rec {
            typ,
            sub,
            def,
            fields: &[],
            vals: Vec::new(),
            raw: body.to_vec(),
            at,
            synthesised: false,
            repaired: false,
            dead: false,
            packed: false,
            checked: false,
            site: None,
            default_only: false,
            run: None,
        };
    };
    let def = def.unwrap();
    let _ = spec;
    let fields = fields_of(def);
    let mut vals: Vec<Option<Val>> = Vec::with_capacity(fields.len());
    let mut c = Cur { b: body, pos: 0, order };
    let mut repaired = false;
    let mut cut = false;

    for (i, f) in fields.iter().enumerate() {
        if cut || c.left() == 0 {
            vals.push(None);
            continue;
        }
        let res = if let Some((elem, count_field)) = f.array {
            let ci = fields.iter().position(|x| x.name == count_field).unwrap();
            let n = vals[ci].as_ref().and_then(|v| v.as_u()).unwrap_or(0) as usize;
            read_array(&mut c, elem, n)
        } else if f.ty == Ty::Vn {
            // GDR typed list: everything after FLD_CNT.
            let rest = c.take(c.left()).unwrap_or(&[]).to_vec();
            Ok(Val::Raw(rest))
        } else {
            read_scalar(&mut c, f.ty)
        };
        match res {
            Ok(v) => vals.push(Some(v)),
            Err(s) => {
                repaired = true;
                cut = true;
                let kept = s.partial.is_some();
                rd(
                    rep,
                    at,
                    def,
                    Some(f.name),
                    Severity::Error,
                    format!("record ends inside this field ({})", s.why),
                    if kept { Action::Truncated } else { Action::Dropped },
                    if kept { Some("kept the bytes that are present".into()) } else { None },
                );
                vals.push(s.partial);
                let _ = i;
            }
        }
    }
    if c.left() > 0 && !cut {
        repaired = true;
        rd(
            rep,
            at,
            def,
            None,
            Severity::Warning,
            format!("{} byte(s) follow the last field", c.left()),
            Action::Dropped,
            None,
        );
    }

    let mut rec = Rec { typ, sub, def: Some(def), fields, vals, raw: Vec::new(), at, synthesised: false, repaired, dead: false, packed: false, checked: false, site: None, default_only: false, run: None };
    fix_counts(&mut rec, order, rep);
    rec
}

/// Make every array's count field agree with the elements actually present.
fn fix_counts(rec: &mut Rec, order: Order, rep: &mut Report) {
    let def = rec.def.unwrap();
    // Arrays that share a count (PLR, MPR, FTR, NMR) are put right together, so that they keep one length.
    let mut seen: Vec<&str> = Vec::new();
    for i in 0..rec.fields.len() {
        let Some((_, cname)) = rec.fields[i].array else { continue };
        if seen.contains(&cname) {
            continue;
        }
        seen.push(cname);
        let ci = rec.idx(cname).unwrap();
        let Some(want) = rec.vals[ci].as_ref().and_then(|v| v.as_u()) else { continue };
        let members: Vec<usize> = (0..rec.fields.len()).filter(|&m| rec.fields[m].array.map(|(_, c)| c) == Some(cname)).collect();
        let len = |rec: &Rec, m: usize| match &rec.vals[m] {
            Some(Val::Arr(a)) => Some(a.len()),
            _ => None,
        };
        let present: Vec<usize> = members.iter().filter_map(|&m| len(rec, m)).collect();
        let names = |ms: &[usize]| ms.iter().map(|&m| rec.fields[m].name).collect::<Vec<_>>().join(", ");
        if present.is_empty() {
            // Every array is absent although the count says otherwise.
            if want != 0 {
                rec.vals[ci] = Some(Val::U(0));
                for &m in &members {
                    rec.vals[m] = Some(Val::Arr(Vec::new()));
                }
                rec.repaired = true;
                rd(rep, rec.at, def, Some(cname), Severity::Error, format!("count is {want} but {} is absent", names(&members)), Action::Corrected, Some("count set to 0".into()));
            }
            continue;
        }
        let n = *present.iter().min().unwrap() as u64;
        let differ: Vec<usize> = members.iter().copied().filter(|&m| len(rec, m).is_some_and(|l| l as u64 != want)).collect();
        if n != want || !differ.is_empty() {
            let have = members.iter().filter_map(|&m| len(rec, m).map(|l| format!("{} {l}", rec.fields[m].name))).collect::<Vec<_>>().join(", ");
            rec.vals[ci] = Some(Val::U(n));
            for &m in &members {
                if let Some(Val::Arr(a)) = &mut rec.vals[m] {
                    a.truncate(n as usize);
                }
            }
            rec.repaired = true;
            let detail = if present.iter().all(|&l| l as u64 == n) { format!("count set to {n}") } else { format!("count set to {n}; the longer arrays cut to {n}") };
            rd(rep, rec.at, def, Some(cname), Severity::Error, format!("count is {want} but the arrays hold {have} element(s)"), Action::Corrected, Some(detail));
        }
        // An array left out while the others are there is written with the spec's missing value for each element.
        let absent: Vec<usize> = members.iter().copied().filter(|&m| len(rec, m).is_none()).collect();
        if n > 0 && !absent.is_empty() {
            for &m in &absent {
                let elem = rec.fields[m].array.unwrap().0;
                rec.vals[m] = Some(Val::Arr(vec![missing_elem(elem); n as usize]));
            }
            rec.repaired = true;
            rd(rep, rec.at, def, Some(cname), Severity::Error, format!("count is {n} but {} is absent", names(&absent)), Action::Placeholder, Some(format!("{} written with {n} placeholder element(s)", names(&absent))));
        }
    }
    if rec.is("GDR") {
        if let (Some(cnt), Some(Val::Raw(b))) = (rec.u("FLD_CNT"), rec.get("GEN_DATA").cloned()) {
            let (good, end) = gdr_walk(&b, order, cnt as usize);
            if good as u64 != cnt || end != b.len() {
                rec.set("GEN_DATA", Val::Raw(b[..end].to_vec()));
                rec.set("FLD_CNT", Val::U(good as u64));
                rec.repaired = true;
                rd(rep, rec.at, def, Some("GEN_DATA"), Severity::Error, format!("FLD_CNT says {cnt} typed field(s); {good} parse cleanly"), Action::Corrected, Some(format!("FLD_CNT set to {good}, {} byte(s) dropped", b.len() - end)));
            }
        }
    }
}

fn max_of(t: Ty) -> u64 {
    match t {
        Ty::U1 | Ty::B1 => 0xFF,
        Ty::U2 => 0xFFFF,
        Ty::U4 => 0xFFFF_FFFF,
        _ => u64::MAX,
    }
}

/// STDF text as a string. A character is one byte, read as Latin-1, as everywhere else in this crate.
pub fn latin1(b: &[u8]) -> String {
    b.iter().map(|&c| c as char).collect()
}

/// One element of an array that has to be written although it is not known.
fn missing_elem(t: Ty) -> Val {
    match t {
        Ty::I1 | Ty::I2 | Ty::I4 => Val::I(0),
        Ty::R4 | Ty::R8 => Val::R(f64::NAN),
        Ty::Cn | Ty::Sn | Ty::C1 => Val::C(Vec::new()),
        Ty::B1 => Val::B(vec![0]),
        Ty::Bn => Val::B(Vec::new()),
        _ => Val::U(0),
    }
}

/// The value a field takes when the spec's missing/invalid encoding is written for it.
pub fn missing_val(f: &Field) -> Val {
    if f.array.is_some() {
        return Val::Arr(Vec::new());
    }
    let num = |n: i64| match f.ty {
        Ty::I1 | Ty::I2 | Ty::I4 => Val::I(n),
        Ty::R4 | Ty::R8 => Val::R(n as f64),
        Ty::B1 => Val::B(vec![n as u8]),
        _ => Val::U(n as u64),
    };
    match f.miss {
        Miss::Space => Val::C(b" ".to_vec()),
        Miss::Len0 => match f.ty {
            Ty::Bn => Val::B(Vec::new()),
            Ty::Dn => Val::D(0, Vec::new()),
            _ => Val::C(Vec::new()),
        },
        Miss::Cnt0 => Val::U(0),
        Miss::Max => Val::U(max_of(f.ty)),
        Miss::Value(n) => num(n),
        Miss::Bit | Miss::Required => num(0),
    }
}

/// The value written for a required field that is missing, with the action to report and a note.
/// Only values the spec itself names are `Defaulted`; the rest are placeholders.
pub fn placeholder(rec: &str, f: &Field) -> (Val, Action, &'static str) {
    let n = f.name;
    if n == "HEAD_NUM" || n == "SITE_NUM" {
        return match rec {
            "PCR" | "HBR" | "SBR" | "TSR" => (Val::U(255), Action::Placeholder, "255 marks an all-sites summary (STDF V4 p.22); the record is treated as the summary"),
            _ => (Val::U(1), Action::Placeholder, "1 is the value for a tester without parallel testing (STDF V4 p.40)"),
        };
    }
    if n.ends_with("_T") || n == "MOD_TIM" {
        return (Val::U(0), Action::Defaulted, "binary 0 is the spec's missing date/time (STDF V4 p.11)");
    }
    match (rec, n) {
        ("PRR", "PART_FLG") => return (Val::B(vec![0x10]), Action::Defaulted, "bit 4 set: no pass/fail indication (STDF V4 p.42)"),
        ("PTR", "TEST_FLG") => return (Val::B(vec![0x42]), Action::Defaulted, "bit 1 set (result invalid) and bit 6 set (no pass/fail indication) (STDF V4 p.47)"),
        ("MPR", "TEST_FLG") | ("FTR", "TEST_FLG") => return (Val::B(vec![0x40]), Action::Defaulted, "bit 6 set: no pass/fail indication (STDF V4 p.52, p.56)"),
        _ => {}
    }
    let v = match f.ty {
        Ty::I1 | Ty::I2 | Ty::I4 => Val::I(0),
        Ty::R4 | Ty::R8 => Val::R(0.0),
        Ty::C1 => Val::C(b" ".to_vec()),
        Ty::Cn | Ty::Sn => Val::C(Vec::new()),
        Ty::B1 => Val::B(vec![0]),
        Ty::Bn => Val::B(Vec::new()),
        Ty::Dn => Val::D(0, Vec::new()),
        _ => Val::U(0),
    };
    (v, Action::Placeholder, "the spec defines no missing value for this field")
}

/// Which Optional Data flag bit marks a field invalid: (flag field, bit, value that means "invalid").
pub fn flag_bit(rec: &str, field: &str) -> Option<(&'static str, u8)> {
    Some(match (rec, field) {
        ("PTR", "RESULT") => ("TEST_FLG", 1),
        ("PTR" | "MPR", "RES_SCAL") => ("OPT_FLAG", 0),
        ("PTR" | "MPR", "LO_LIMIT" | "LLM_SCAL") => ("OPT_FLAG", 4),
        ("PTR" | "MPR", "HI_LIMIT" | "HLM_SCAL") => ("OPT_FLAG", 5),
        ("PTR" | "MPR", "LO_SPEC") => ("OPT_FLAG", 2),
        ("PTR" | "MPR", "HI_SPEC") => ("OPT_FLAG", 3),
        ("MPR", "START_IN" | "INCR_IN") => ("OPT_FLAG", 1),
        ("TSR", "TEST_MIN") => ("OPT_FLAG", 0),
        ("TSR", "TEST_MAX") => ("OPT_FLAG", 1),
        ("TSR", "TEST_TIM") => ("OPT_FLAG", 2),
        ("TSR", "TST_SUMS") => ("OPT_FLAG", 4),
        ("TSR", "TST_SQRS") => ("OPT_FLAG", 5),
        ("FTR", "CYCL_CNT") => ("OPT_FLAG", 0),
        ("FTR", "REL_VADR") => ("OPT_FLAG", 1),
        ("FTR", "REPT_CNT") => ("OPT_FLAG", 2),
        ("FTR", "NUM_FAIL") => ("OPT_FLAG", 3),
        ("FTR", "XFAIL_AD" | "YFAIL_AD") => ("OPT_FLAG", 4),
        ("FTR", "VECT_OFF") => ("OPT_FLAG", 5),
        _ => return None,
    })
}

/// Fill every field that must be present: required fields that were omitted, and optional fields that sit before a
/// required or present field ("it is never legal to omit an optional field from the middle of the record", V4 p.11).
pub fn complete(rec: &mut Rec, rep: &mut Report) {
    let Some(def) = rec.def else { return };
    if rec.fields.is_empty() {
        return;
    }
    let last_some = rec.vals.iter().rposition(|v| v.is_some());
    let last_req = rec.fields.iter().rposition(|f| !f.optional());
    let upto = match (last_some, last_req) {
        (Some(a), Some(b)) => a.max(b),
        (Some(a), None) => a,
        (None, Some(b)) => b,
        (None, None) => return,
    };
    let mut optional_filled = 0usize;
    let mut filled_flags: Vec<(&'static str, u8)> = Vec::new();
    for i in 0..=upto {
        if rec.vals[i].is_some() {
            continue;
        }
        let f = rec.fields[i].clone();
        rec.repaired = true;
        if f.optional() {
            rec.vals[i] = Some(missing_val(&f));
            optional_filled += 1;
            if let Some(fb) = flag_bit(def.name, f.name) {
                filled_flags.push(fb);
            }
        } else {
            let (v, act, note) = placeholder(def.name, &f);
            rec.vals[i] = Some(v);
            let sev = if act == Action::Defaulted { Severity::Warning } else { Severity::Error };
            rd(rep, rec.at, def, Some(f.name), sev, "required field is missing".into(), act, Some(note.into()));
        }
    }
    if optional_filled > 0 {
        rd(
            rep,
            rec.at,
            def,
            None,
            Severity::Warning,
            format!("{optional_filled} optional field(s) sit before a field that had to be written"),
            Action::Defaulted,
            Some("the spec's missing/invalid encoding was written for each (STDF V4 p.11)".into()),
        );
    }
    for (flag, bit) in filled_flags {
        if let Some(Val::B(b)) = rec.get(flag).cloned() {
            if let Some(&x) = b.first() {
                rec.set(flag, Val::B(vec![x | (1 << bit)]));
            }
        }
    }
}

/// Write the record body. Omitted trailing fields stay omitted.
pub fn encode(rec: &Rec, order: Order) -> Vec<u8> {
    if rec.packed || rec.fields.is_empty() {
        return rec.raw.clone();
    }
    let mut out = Vec::new();
    let last = rec.vals.iter().rposition(|v| v.is_some());
    let Some(last) = last else { return out };
    for i in 0..=last {
        let f = &rec.fields[i];
        let v = rec.vals[i].clone().unwrap_or_else(|| missing_val(f));
        write_val(&mut out, f, &v, order);
    }
    out
}

fn put_uint(out: &mut Vec<u8>, v: u64, n: usize, order: Order) {
    match order {
        Order::Le => out.extend((0..n).map(|i| (v >> (8 * i)) as u8)),
        Order::Be => out.extend((0..n).rev().map(|i| (v >> (8 * i)) as u8)),
    }
}

fn write_scalar(out: &mut Vec<u8>, t: Ty, v: &Val, order: Order) {
    match (t, v) {
        (Ty::U1 | Ty::U2 | Ty::U4 | Ty::U8, Val::U(x)) => put_uint(out, *x, width(t), order),
        (Ty::I1 | Ty::I2 | Ty::I4, Val::I(x)) => put_uint(out, *x as u64, width(t), order),
        (Ty::R4, Val::R(x)) => put_uint(out, (*x as f32).to_bits() as u64, 4, order),
        (Ty::R8, Val::R(x)) => put_uint(out, x.to_bits(), 8, order),
        (Ty::C1 | Ty::B1, Val::C(b) | Val::B(b)) => out.push(b.first().copied().unwrap_or(b' ')),
        (Ty::Cn, Val::C(b)) | (Ty::Bn, Val::B(b)) => {
            let n = b.len().min(255);
            out.push(n as u8);
            out.extend_from_slice(&b[..n]);
        }
        (Ty::Sn, Val::C(b)) => {
            let n = b.len().min(65535);
            put_uint(out, n as u64, 2, order);
            out.extend_from_slice(&b[..n]);
        }
        (Ty::Dn, Val::D(bits, b)) => {
            put_uint(out, *bits as u64, 2, order);
            out.extend_from_slice(b);
        }
        // A value of another type than the field's: the field is still written, as zeros, so that the fields after
        // it stay in their places.
        _ => {
            debug_assert!(false, "{v:?} written to a {t:?} field");
            let n = match t {
                Ty::Sn | Ty::Dn => 2,
                Ty::Cn | Ty::Bn | Ty::C1 | Ty::B1 => 1,
                _ => width(t),
            };
            out.extend(std::iter::repeat_n(0u8, n));
        }
    }
}

fn write_val(out: &mut Vec<u8>, f: &Field, v: &Val, order: Order) {
    if let Some((elem, _)) = f.array {
        if let Val::Arr(a) = v {
            if elem == Ty::N1 {
                for pair in a.chunks(2) {
                    let lo = pair[0].as_u().unwrap_or(0) as u8 & 0x0F;
                    let hi = pair.get(1).and_then(|x| x.as_u()).unwrap_or(0) as u8 & 0x0F;
                    out.push(lo | (hi << 4));
                }
            } else {
                for e in a {
                    write_scalar(out, elem, e, order);
                }
            }
        }
        return;
    }
    if f.ty == Ty::Vn {
        if let Val::Raw(b) = v {
            out.extend_from_slice(b);
        }
        return;
    }
    write_scalar(out, f.ty, v, order);
}
