//! A small spec-valid STDF file written byte by byte from STDF-v4-spec.pdf, not through the crate's own layout table,
//! so the tests do not agree with the reader merely because both share one mistake.

#![allow(dead_code)]

#[derive(Clone, Copy, PartialEq)]
pub enum E {
    Le,
    Be,
}

pub struct W {
    pub e: E,
    pub out: Vec<u8>,
}

impl W {
    pub fn new(e: E) -> Self {
        W { e, out: Vec::new() }
    }
    pub fn u1(&mut self, v: u8) {
        self.out.push(v);
    }
    pub fn u2(&mut self, v: u16) {
        self.out.extend_from_slice(&if self.e == E::Le { v.to_le_bytes() } else { v.to_be_bytes() });
    }
    pub fn u4(&mut self, v: u32) {
        self.out.extend_from_slice(&if self.e == E::Le { v.to_le_bytes() } else { v.to_be_bytes() });
    }
    pub fn i2(&mut self, v: i16) {
        self.u2(v as u16);
    }
    pub fn r4(&mut self, v: f32) {
        self.u4(v.to_bits());
    }
    pub fn cn(&mut self, s: &str) {
        self.out.push(s.len() as u8);
        self.out.extend_from_slice(s.as_bytes());
    }
    pub fn c1(&mut self, c: u8) {
        self.out.push(c);
    }
}

/// Header + body for one record.
pub fn rec(e: E, typ: u8, sub: u8, body: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    let l = body.len() as u16;
    v.extend_from_slice(&if e == E::Le { l.to_le_bytes() } else { l.to_be_bytes() });
    v.push(typ);
    v.push(sub);
    v.extend_from_slice(body);
    v
}

pub fn body(e: E, f: impl FnOnce(&mut W)) -> Vec<u8> {
    let mut w = W::new(e);
    f(&mut w);
    w.out
}

/// FAR, MIR, WCR, WIR, 4 x (PIR, PTR, PTR, PRR), WRR, TSR, HBR, SBR, PCR, MRR as separate records.
pub fn valid_records(e: E) -> Vec<Vec<u8>> {
    let mut r = Vec::new();
    r.push(rec(e, 0, 10, &body(e, |w| {
        w.u1(if e == E::Le { 2 } else { 1 });
        w.u1(4);
    })));
    r.push(rec(e, 1, 10, &body(e, |w| {
        w.u4(1_700_000_000);
        w.u4(1_700_000_300);
        w.u1(1);
        w.c1(b'P');
        w.c1(b' ');
        w.c1(b' ');
        w.u2(65535);
        w.c1(b' ');
        for s in ["LOT1", "PART", "node", "tester", "job"] {
            w.cn(s);
        }
        for _ in 0..25 {
            w.cn("");
        }
    })));
    r.push(rec(e, 2, 30, &body(e, |w| {
        w.r4(200.0);
        w.r4(5.0);
        w.r4(4.0);
        w.u1(3);
        w.c1(b'D');
        w.i2(0);
        w.i2(0);
        w.c1(b'R');
        w.c1(b'D');
    })));
    r.push(rec(e, 2, 10, &body(e, |w| {
        w.u1(1);
        w.u1(255);
        w.u4(1_700_000_300);
        w.cn("W01");
    })));
    for n in 0..4i16 {
        r.push(rec(e, 5, 10, &body(e, |w| {
            w.u1(1);
            w.u1(1);
        })));
        for t in 0..2u32 {
            r.push(rec(e, 15, 10, &body(e, |w| {
                w.u4(100 + t);
                w.u1(1);
                w.u1(1);
                w.u1(0);
                w.u1(0);
                w.r4(1.5 + n as f32);
                w.cn("");
                w.cn("");
                w.u1(0x02); // OPT_FLAG: only the reserved bit 1 (must be 1) set; every value is valid
                w.out.push(0);
                w.out.push(0);
                w.out.push(0);
                w.r4(0.0);
                w.r4(3.0);
                w.cn("V");
            })));
        }
        r.push(rec(e, 5, 20, &body(e, |w| {
            w.u1(1);
            w.u1(1);
            w.u1(0);
            w.u2(2);
            w.u2(1);
            w.u2(1);
            w.i2(n);
            w.i2(-n);
            w.u4(100);
            w.cn("");
            w.cn("");
            w.cn("");
        })));
    }
    r.push(rec(e, 2, 20, &body(e, |w| {
        w.u1(1);
        w.u1(255);
        w.u4(1_700_000_900);
        w.u4(4);
        w.u4(0xFFFF_FFFF);
        w.u4(0xFFFF_FFFF);
        w.u4(4);
        w.u4(0xFFFF_FFFF);
        w.cn("W01");
    })));
    r.push(rec(e, 10, 30, &body(e, |w| {
        w.u1(255);
        w.u1(255);
        w.c1(b'P');
        w.u4(100);
        w.u4(4);
        w.u4(0);
        w.u4(0);
        w.cn("t100");
    })));
    r.push(rec(e, 1, 40, &body(e, |w| {
        w.u1(255);
        w.u1(255);
        w.u2(1);
        w.u4(4);
        w.c1(b'P');
        w.cn("pass");
    })));
    r.push(rec(e, 1, 50, &body(e, |w| {
        w.u1(255);
        w.u1(255);
        w.u2(1);
        w.u4(4);
        w.c1(b'P');
        w.cn("pass");
    })));
    r.push(rec(e, 1, 30, &body(e, |w| {
        w.u1(255);
        w.u1(255);
        w.u4(4);
        w.u4(0xFFFF_FFFF);
        w.u4(0xFFFF_FFFF);
        w.u4(4);
        w.u4(0xFFFF_FFFF);
    })));
    r.push(rec(e, 1, 20, &body(e, |w| {
        w.u4(1_700_000_900);
        w.c1(b' ');
    })));
    r
}

pub fn valid_file(e: E) -> Vec<u8> {
    valid_records(e).concat()
}
