//! STDF record layouts, written from the specifications in `~/projects/wafertools/specs`:
//! `STDF-v4-spec.pdf` ("V4") and `stdf_V4-2007_spec.pdf` ("V4-2007").
//!
//! One copy of every layout. Each record lists its fields in the spec's order as `NAME:TYPE[:COUNT_FIELD][?MISSING]`.
//!
//! * `TYPE` is a spec data type code: `U1 U2 U4 U8 I1 I2 I4 R4 R8 C1 Cn Sn B1 Bn Dn`, or an array `kTYPE` whose element
//!   count is the earlier field named by `COUNT_FIELD` (`kU2`, `kN1`, `kCn`, ...). `Vn` is the GDR's typed field list.
//! * A field with no `?` is **required**: the spec's "Missing/Invalid Data Flag" column is empty for it (V4 p.11).
//! * `?X` marks an optional field and gives the spec's missing/invalid encoding: `sp` a space, `len0` a zero length
//!   byte, `cnt0` a zero count, `bit` a flag bit in an Optional Data byte, `max` the all-ones value of the type, or a
//!   number (the reserved value).

/// Where a layout comes from, for the report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Since {
    V4,
    V4_2007,
}

/// One record type.
#[derive(Debug)]
pub struct RecDef {
    pub typ: u8,
    pub sub: u8,
    pub name: &'static str,
    pub since: Since,
    /// Spec location, e.g. "STDF V4 p.18-20".
    pub spec: &'static str,
    /// Fields in spec order. `None` for records this tool frames but does not decode (their bytes pass through).
    pub fields: Option<&'static str>,
}

macro_rules! rec {
    ($t:expr, $s:expr, $n:expr, $since:ident, $spec:expr, $f:expr) => {
        RecDef { typ: $t, sub: $s, name: $n, since: Since::$since, spec: $spec, fields: Some($f) }
    };
}
macro_rules! raw {
    ($t:expr, $s:expr, $n:expr, $since:ident, $spec:expr) => {
        RecDef { typ: $t, sub: $s, name: $n, since: Since::$since, spec: $spec, fields: None }
    };
}

pub static RECORDS: &[RecDef] = &[
    rec!(0, 10, "FAR", V4, "STDF V4 p.16", "CPU_TYPE:U1 STDF_VER:U1"),
    rec!(0, 20, "ATR", V4, "STDF V4 p.17", "MOD_TIM:U4 CMD_LINE:Cn"),
    rec!(0, 30, "VUR", V4_2007, "STDF V4-2007 p.28", "UPD_NAM:Cn"),
    rec!(
        1, 10, "MIR", V4, "STDF V4 p.18-20",
        "SETUP_T:U4 START_T:U4 STAT_NUM:U1 MODE_COD:C1?sp RTST_COD:C1?sp PROT_COD:C1?sp BURN_TIM:U2?65535 CMOD_COD:C1?sp \
         LOT_ID:Cn PART_TYP:Cn NODE_NAM:Cn TSTR_TYP:Cn JOB_NAM:Cn JOB_REV:Cn?len0 SBLOT_ID:Cn?len0 OPER_NAM:Cn?len0 \
         EXEC_TYP:Cn?len0 EXEC_VER:Cn?len0 TEST_COD:Cn?len0 TST_TEMP:Cn?len0 USER_TXT:Cn?len0 AUX_FILE:Cn?len0 \
         PKG_TYP:Cn?len0 FAMLY_ID:Cn?len0 DATE_COD:Cn?len0 FACIL_ID:Cn?len0 FLOOR_ID:Cn?len0 PROC_ID:Cn?len0 \
         OPER_FRQ:Cn?len0 SPEC_NAM:Cn?len0 SPEC_VER:Cn?len0 FLOW_ID:Cn?len0 SETUP_ID:Cn?len0 DSGN_REV:Cn?len0 \
         ENG_ID:Cn?len0 ROM_COD:Cn?len0 SERL_NUM:Cn?len0 SUPR_NAM:Cn?len0"
    ),
    rec!(1, 20, "MRR", V4, "STDF V4 p.21", "FINISH_T:U4 DISP_COD:C1?sp USR_DESC:Cn?len0 EXC_DESC:Cn?len0"),
    rec!(
        1, 30, "PCR", V4, "STDF V4 p.22",
        "HEAD_NUM:U1 SITE_NUM:U1 PART_CNT:U4 RTST_CNT:U4?max ABRT_CNT:U4?max GOOD_CNT:U4?max FUNC_CNT:U4?max"
    ),
    rec!(1, 40, "HBR", V4, "STDF V4 p.23",
        "HEAD_NUM:U1 SITE_NUM:U1 HBIN_NUM:U2 HBIN_CNT:U4 HBIN_PF:C1?sp HBIN_NAM:Cn?len0"),
    rec!(1, 50, "SBR", V4, "STDF V4 p.25",
        "HEAD_NUM:U1 SITE_NUM:U1 SBIN_NUM:U2 SBIN_CNT:U4 SBIN_PF:C1?sp SBIN_NAM:Cn?len0"),
    rec!(1, 60, "PMR", V4, "STDF V4 p.27",
        "PMR_INDX:U2 CHAN_TYP:U2?0 CHAN_NAM:Cn?len0 PHY_NAM:Cn?len0 LOG_NAM:Cn?len0 HEAD_NUM:U1?1 SITE_NUM:U1?1"),
    rec!(1, 62, "PGR", V4, "STDF V4 p.29",
        "GRP_INDX:U2 GRP_NAM:Cn?len0 INDX_CNT:U2 PMR_INDX:kU2:INDX_CNT?cnt0"),
    rec!(
        1, 63, "PLR", V4, "STDF V4 p.30-31",
        "GRP_CNT:U2 GRP_INDX:kU2:GRP_CNT GRP_MODE:kU2:GRP_CNT?0 GRP_RADX:kU1:GRP_CNT?0 PGM_CHAR:kCn:GRP_CNT?len0 \
         RTN_CHAR:kCn:GRP_CNT?len0 PGM_CHAL:kCn:GRP_CNT?len0 RTN_CHAL:kCn:GRP_CNT?len0"
    ),
    rec!(1, 70, "RDR", V4, "STDF V4 p.32", "NUM_BINS:U2 RTST_BIN:kU2:NUM_BINS?cnt0"),
    rec!(
        1, 80, "SDR", V4, "STDF V4 p.33-34",
        "HEAD_NUM:U1 SITE_GRP:U1 SITE_CNT:U1 SITE_NUM:kU1:SITE_CNT HAND_TYP:Cn?len0 HAND_ID:Cn?len0 CARD_TYP:Cn?len0 \
         CARD_ID:Cn?len0 LOAD_TYP:Cn?len0 LOAD_ID:Cn?len0 DIB_TYP:Cn?len0 DIB_ID:Cn?len0 CABL_TYP:Cn?len0 \
         CABL_ID:Cn?len0 CONT_TYP:Cn?len0 CONT_ID:Cn?len0 LASR_TYP:Cn?len0 LASR_ID:Cn?len0 EXTR_TYP:Cn?len0 \
         EXTR_ID:Cn?len0"
    ),
    raw!(1, 90, "PSR", V4_2007, "STDF V4-2007 p.42-43"),
    rec!(1, 91, "NMR", V4_2007, "STDF V4-2007 p.55",
        "CONT_FLG:B1 TOTM_CNT:U2 LOCM_CNT:U2 PMR_INDX:kU2:LOCM_CNT?cnt0 ATPG_NAM:kCn:LOCM_CNT?cnt0"),
    rec!(1, 92, "CNR", V4_2007, "STDF V4-2007 p.56", "CHN_NUM:U2 BIT_POS:U4 CELL_NAM:Sn"),
    rec!(1, 93, "SSR", V4_2007, "STDF V4-2007 p.57", "SSR_NAM:Cn?len0 CHN_CNT:U2 CHN_LIST:kU2:CHN_CNT?cnt0"),
    rec!(
        1, 94, "CDR", V4_2007, "STDF V4-2007 p.58-59",
        "CONT_FLG:B1 CDR_INDX:U2 CHN_NAM:Cn?len0 CHN_LEN:U4 SIN_PIN:U2?0 SOUT_PIN:U2?0 MSTR_CNT:U1 \
         M_CLKS:kU2:MSTR_CNT?cnt0 SLAV_CNT:U1 S_CLKS:kU2:SLAV_CNT?cnt0 INV_VAL:U1?255 LST_CNT:U2 \
         CELL_LST:kSn:LST_CNT?cnt0"
    ),
    rec!(2, 10, "WIR", V4, "STDF V4 p.35", "HEAD_NUM:U1 SITE_GRP:U1?255 START_T:U4 WAFER_ID:Cn?len0"),
    rec!(
        2, 20, "WRR", V4, "STDF V4 p.36-37",
        "HEAD_NUM:U1 SITE_GRP:U1?255 FINISH_T:U4 PART_CNT:U4 RTST_CNT:U4?max ABRT_CNT:U4?max GOOD_CNT:U4?max \
         FUNC_CNT:U4?max WAFER_ID:Cn?len0 FABWF_ID:Cn?len0 FRAME_ID:Cn?len0 MASK_ID:Cn?len0 USR_DESC:Cn?len0 \
         EXC_DESC:Cn?len0"
    ),
    rec!(
        2, 30, "WCR", V4, "STDF V4 p.38-39",
        "WAFR_SIZ:R4?0 DIE_HT:R4?0 DIE_WID:R4?0 WF_UNITS:U1?0 WF_FLAT:C1?sp CENTER_X:I2?-32768 CENTER_Y:I2?-32768 \
         POS_X:C1?sp POS_Y:C1?sp"
    ),
    rec!(5, 10, "PIR", V4, "STDF V4 p.40", "HEAD_NUM:U1 SITE_NUM:U1"),
    rec!(
        5, 20, "PRR", V4, "STDF V4 p.41-42",
        "HEAD_NUM:U1 SITE_NUM:U1 PART_FLG:B1 NUM_TEST:U2 HARD_BIN:U2 SOFT_BIN:U2?65535 X_COORD:I2?-32768 \
         Y_COORD:I2?-32768 TEST_T:U4?0 PART_ID:Cn?len0 PART_TXT:Cn?len0 PART_FIX:Bn?len0"
    ),
    rec!(
        10, 30, "TSR", V4, "STDF V4 p.43-44",
        "HEAD_NUM:U1 SITE_NUM:U1 TEST_TYP:C1?sp TEST_NUM:U4 EXEC_CNT:U4?max FAIL_CNT:U4?max ALRM_CNT:U4?max \
         TEST_NAM:Cn?len0 SEQ_NAME:Cn?len0 TEST_LBL:Cn?len0 OPT_FLAG:B1?255 TEST_TIM:R4?bit TEST_MIN:R4?bit \
         TEST_MAX:R4?bit TST_SUMS:R4?bit TST_SQRS:R4?bit"
    ),
    rec!(
        15, 10, "PTR", V4, "STDF V4 p.45-50",
        "TEST_NUM:U4 HEAD_NUM:U1 SITE_NUM:U1 TEST_FLG:B1 PARM_FLG:B1 RESULT:R4?bit TEST_TXT:Cn?len0 ALARM_ID:Cn?len0 \
         OPT_FLAG:B1?255 RES_SCAL:I1?bit LLM_SCAL:I1?bit HLM_SCAL:I1?bit LO_LIMIT:R4?bit HI_LIMIT:R4?bit UNITS:Cn?len0 \
         C_RESFMT:Cn?len0 C_LLMFMT:Cn?len0 C_HLMFMT:Cn?len0 LO_SPEC:R4?bit HI_SPEC:R4?bit"
    ),
    rec!(
        15, 15, "MPR", V4, "STDF V4 p.51-54",
        "TEST_NUM:U4 HEAD_NUM:U1 SITE_NUM:U1 TEST_FLG:B1 PARM_FLG:B1 RTN_ICNT:U2?cnt0 RSLT_CNT:U2?cnt0 \
         RTN_STAT:kN1:RTN_ICNT?cnt0 RTN_RSLT:kR4:RSLT_CNT?cnt0 TEST_TXT:Cn?len0 ALARM_ID:Cn?len0 OPT_FLAG:B1?255 \
         RES_SCAL:I1?bit LLM_SCAL:I1?bit HLM_SCAL:I1?bit LO_LIMIT:R4?bit HI_LIMIT:R4?bit START_IN:R4?bit \
         INCR_IN:R4?bit RTN_INDX:kU2:RTN_ICNT?cnt0 UNITS:Cn?len0 UNITS_IN:Cn?len0 C_RESFMT:Cn?len0 \
         C_LLMFMT:Cn?len0 C_HLMFMT:Cn?len0 LO_SPEC:R4?bit HI_SPEC:R4?bit"
    ),
    rec!(
        15, 20, "FTR", V4, "STDF V4 p.55-59",
        "TEST_NUM:U4 HEAD_NUM:U1 SITE_NUM:U1 TEST_FLG:B1 OPT_FLAG:B1?255 CYCL_CNT:U4?bit REL_VADR:U4?bit REPT_CNT:U4?bit \
         NUM_FAIL:U4?bit XFAIL_AD:I4?bit YFAIL_AD:I4?bit VECT_OFF:I2?bit RTN_ICNT:U2?cnt0 PGM_ICNT:U2?cnt0 \
         RTN_INDX:kU2:RTN_ICNT?cnt0 RTN_STAT:kN1:RTN_ICNT?cnt0 PGM_INDX:kU2:PGM_ICNT?cnt0 PGM_STAT:kN1:PGM_ICNT?cnt0 \
         FAIL_PIN:Dn?len0 VECT_NAM:Cn?len0 TIME_SET:Cn?len0 OP_CODE:Cn?len0 TEST_TXT:Cn?len0 ALARM_ID:Cn?len0 \
         PROG_TXT:Cn?len0 RSLT_TXT:Cn?len0 PATG_NUM:U1?255 SPIN_MAP:Dn?len0"
    ),
    raw!(15, 30, "STR", V4_2007, "STDF V4-2007 p.44-54"),
    rec!(20, 10, "BPS", V4, "STDF V4 p.60", "SEQ_NAME:Cn?len0"),
    rec!(20, 20, "EPS", V4, "STDF V4 p.61", ""),
    rec!(50, 10, "GDR", V4, "STDF V4 p.62-63", "FLD_CNT:U2 GEN_DATA:Vn"),
    rec!(50, 30, "DTR", V4, "STDF V4 p.64", "TEXT_DAT:Cn"),
];

pub fn lookup(typ: u8, sub: u8) -> Option<&'static RecDef> {
    RECORDS.iter().find(|r| r.typ == typ && r.sub == sub)
}

pub fn by_name(name: &str) -> Option<&'static RecDef> {
    RECORDS.iter().find(|r| r.name == name)
}

/// Field data types.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ty {
    U1,
    U2,
    U4,
    U8,
    I1,
    I2,
    I4,
    R4,
    R8,
    C1,
    Cn,
    Sn,
    B1,
    Bn,
    Dn,
    N1,
    /// GDR: FLD_CNT typed fields.
    Vn,
}

/// The spec's missing/invalid encoding for an optional field.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Miss {
    /// Required: the spec gives no way to mark it missing.
    Required,
    Space,
    Len0,
    Cnt0,
    /// Flagged missing by a bit in an Optional Data byte.
    Bit,
    /// All ones for the type (4,294,967,295 for U4).
    Max,
    Value(i64),
}

#[derive(Clone, Debug)]
pub struct Field {
    pub name: &'static str,
    pub ty: Ty,
    /// For an array field: the element type and the name of the field holding the count.
    pub array: Option<(Ty, &'static str)>,
    pub miss: Miss,
}

impl Field {
    pub fn optional(&self) -> bool {
        self.miss != Miss::Required
    }
}

fn parse_ty(s: &str) -> Ty {
    match s {
        "U1" => Ty::U1,
        "U2" => Ty::U2,
        "U4" => Ty::U4,
        "U8" => Ty::U8,
        "I1" => Ty::I1,
        "I2" => Ty::I2,
        "I4" => Ty::I4,
        "R4" => Ty::R4,
        "R8" => Ty::R8,
        "C1" => Ty::C1,
        "Cn" => Ty::Cn,
        "Sn" => Ty::Sn,
        "B1" => Ty::B1,
        "Bn" => Ty::Bn,
        "Dn" => Ty::Dn,
        "N1" => Ty::N1,
        "Vn" => Ty::Vn,
        other => panic!("layout: unknown type {other}"),
    }
}

/// The parsed layout of a record type, built once and shared by every record of that type.
pub fn fields_of(def: &'static RecDef) -> &'static [Field] {
    static TABLE: std::sync::OnceLock<std::collections::HashMap<(u8, u8), Vec<Field>>> = std::sync::OnceLock::new();
    let t = TABLE.get_or_init(|| RECORDS.iter().map(|d| ((d.typ, d.sub), parse_fields(d.fields.unwrap_or("")))).collect());
    t.get(&(def.typ, def.sub)).map(|v| v.as_slice()).unwrap_or(&[])
}

/// Parse a layout string.
pub fn parse_fields(spec: &'static str) -> Vec<Field> {
    spec.split_whitespace()
        .map(|tok| {
            let (head, miss) = match tok.split_once('?') {
                Some((h, m)) => (h, parse_miss(m)),
                None => (tok, Miss::Required),
            };
            let mut it = head.split(':');
            let name = it.next().unwrap();
            let ty = it.next().expect("layout: field without type");
            let count = it.next();
            match (ty.strip_prefix('k'), count) {
                (Some(elem), Some(c)) => Field { name, ty: Ty::Vn, array: Some((parse_ty(elem), c)), miss },
                (None, None) => Field { name, ty: parse_ty(ty), array: None, miss },
                _ => panic!("layout: bad field {tok}"),
            }
        })
        .collect()
}

fn parse_miss(m: &str) -> Miss {
    match m {
        "sp" => Miss::Space,
        "len0" => Miss::Len0,
        "cnt0" => Miss::Cnt0,
        "bit" => Miss::Bit,
        "max" => Miss::Max,
        n => Miss::Value(n.parse().unwrap_or_else(|_| panic!("layout: bad missing value {n}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_layout_parses() {
        for r in RECORDS {
            if let Some(f) = r.fields {
                let fields = parse_fields(f);
                // Every array's count field exists earlier in the record.
                for (i, fld) in fields.iter().enumerate() {
                    if let Some((_, c)) = fld.array {
                        assert!(fields[..i].iter().any(|x| x.name == c), "{}: {} counts by missing {}", r.name, fld.name, c);
                    }
                }
            }
        }
    }

    #[test]
    fn codes_are_unique() {
        for (i, a) in RECORDS.iter().enumerate() {
            for b in &RECORDS[i + 1..] {
                assert!(!(a.typ == b.typ && a.sub == b.sub), "{} and {} share a code", a.name, b.name);
            }
        }
    }
}
