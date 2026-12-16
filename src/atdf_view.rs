//! Records as ATDF shows them: each record type's fields under the specification's names, in ATDF order, with the STDF
//! fields and flag bits behind each one. The ATDF reader, the viewer and the editor all take the names from here or from
//! the reader's one-to-one table.

use crate::atdf::{self, SIMPLE};
use crate::layout::{Miss, Ty};
use crate::record::{missing_val, Rec, Val};
use crate::report::{Report, Severity};

/// Field names the reader also uses in its messages.
pub(crate) const PASS_FAIL: &str = "Pass/Fail Flag";
pub(crate) const ALARMS: &str = "Alarm Flags";
pub(crate) const COMPARE: &str = "Limit Compare";

/// One ATDF field of a record.
pub(crate) struct Field {
    pub name: &'static str,
    /// The STDF field that holds the value; empty for a field that is only flag bits.
    pub stdf: &'static str,
    /// Bits of STDF flag fields that this field sets: (flag field, mask).
    pub bits: &'static [(&'static str, u8)],
    pub hint: &'static str,
}

const fn f(name: &'static str, stdf: &'static str, bits: &'static [(&'static str, u8)], hint: &'static str) -> Field {
    Field { name, stdf, bits, hint }
}

const NUM: &str = "whole number";
const REAL: &str = "number, or blank";
const TEXT: &str = "text, or blank";
const LIST: &str = "list separated by commas, or blank";
const SCALE: &str = "whole number: the power of ten for display, or blank";
const PF: &str = "P, F, A, or blank for no pass/fail indication";
const CMPH: &str = "L, H, LH, or blank";

const PRR: &[Field] = &[
    f("Head Number", "HEAD_NUM", &[], NUM),
    f("Site Number", "SITE_NUM", &[], NUM),
    f("Part ID", "PART_ID", &[], TEXT),
    f("Num. of Tests", "NUM_TEST", &[], NUM),
    f("Pass/Fail Code", "", &[("PART_FLG", 0x18)], "P, F, or blank for no pass/fail indication"),
    f("Hardware Bin", "HARD_BIN", &[], NUM),
    f("Software Bin", "SOFT_BIN", &[], "whole number, or blank"),
    f("X Coordinate", "X_COORD", &[], "whole number, or blank"),
    f("Y Coordinate", "Y_COORD", &[], "whole number, or blank"),
    f("Retest Code", "", &[("PART_FLG", 0x03)], "I (same Part ID), C (same X/Y coordinates), or blank if not a retest"),
    f("Abort Code", "", &[("PART_FLG", 0x04)], "Y if testing was aborted, or blank"),
    f("Test Time", "TEST_T", &[], "milliseconds, or blank"),
    f("Part Text", "PART_TXT", &[], TEXT),
    f("Part Fix Data", "PART_FIX", &[], "hexadecimal digits, or blank"),
];

const TSR: &[Field] = &[
    f("Head Number", "HEAD_NUM", &[], "whole number, or blank for all heads"),
    f("Site Number", "SITE_NUM", &[], "whole number, or blank for all sites"),
    f("Test Number", "TEST_NUM", &[], NUM),
    f("Test Name", "TEST_NAM", &[], TEXT),
    f("Test Type", "TEST_TYP", &[], "P, F, M, or blank"),
    f("Execut. Count", "EXEC_CNT", &[], "whole number, or blank"),
    f("Fail Count", "FAIL_CNT", &[], "whole number, or blank"),
    f("Alarm Count", "ALRM_CNT", &[], "whole number, or blank"),
    f("Sequencer Name", "SEQ_NAME", &[], TEXT),
    f("Test Label", "TEST_LBL", &[], TEXT),
    f("Test Time", "TEST_TIM", &[("OPT_FLAG", 0x04)], REAL),
    f("Test Min", "TEST_MIN", &[("OPT_FLAG", 0x01)], REAL),
    f("Test Max", "TEST_MAX", &[("OPT_FLAG", 0x02)], REAL),
    f("Test Sums", "TST_SUMS", &[("OPT_FLAG", 0x10)], REAL),
    f("Test Squares", "TST_SQRS", &[("OPT_FLAG", 0x20)], REAL),
];

const PTR: &[Field] = &[
    f("Test Number", "TEST_NUM", &[], NUM),
    f("Head Number", "HEAD_NUM", &[], NUM),
    f("Site Number", "SITE_NUM", &[], NUM),
    f("Test Result", "RESULT", &[("TEST_FLG", 0x02)], REAL),
    f(PASS_FAIL, "", &[("TEST_FLG", 0xC0), ("PARM_FLG", 0x20)], PF),
    f(ALARMS, "", &[("TEST_FLG", 0x3D), ("PARM_FLG", 0x1F)], "any of A U T N X S D O H L, or blank"),
    f("Test Text", "TEST_TXT", &[], TEXT),
    f("Alarm ID", "ALARM_ID", &[], TEXT),
    f(COMPARE, "", &[("PARM_FLG", 0xC0)], CMPH),
    f("Test Units", "UNITS", &[], TEXT),
    f("Low Limit", "LO_LIMIT", &[("OPT_FLAG", 0x50)], REAL),
    f("High Limit", "HI_LIMIT", &[("OPT_FLAG", 0xA0)], REAL),
    f("Result Format", "C_RESFMT", &[], TEXT),
    f("Lo Limit Fmt", "C_LLMFMT", &[], TEXT),
    f("Hi Limit Fmt", "C_HLMFMT", &[], TEXT),
    f("Lo Spec. Limit", "LO_SPEC", &[("OPT_FLAG", 0x04)], REAL),
    f("Hi Spec. Limit", "HI_SPEC", &[("OPT_FLAG", 0x08)], REAL),
    f("Result scale", "RES_SCAL", &[("OPT_FLAG", 0x01)], SCALE),
    f("Lo Limit Scale", "LLM_SCAL", &[], SCALE),
    f("Hi Limit Scale", "HLM_SCAL", &[], SCALE),
];

const MPR: &[Field] = &[
    f("Test Number", "TEST_NUM", &[], NUM),
    f("Head Number", "HEAD_NUM", &[], NUM),
    f("Site Number", "SITE_NUM", &[], NUM),
    f("States Array", "RTN_STAT", &[], "hexadecimal states separated by commas, or blank"),
    f("Results Array", "RTN_RSLT", &[], LIST),
    f(PASS_FAIL, "", &[("TEST_FLG", 0xC0), ("PARM_FLG", 0x20)], PF),
    f(ALARMS, "", &[("TEST_FLG", 0x3D), ("PARM_FLG", 0x1F)], "any of A U T N X S D O H L, or blank"),
    f("Test Text", "TEST_TXT", &[], TEXT),
    f("Alarm ID", "ALARM_ID", &[], TEXT),
    f(COMPARE, "", &[("PARM_FLG", 0xC0)], CMPH),
    f("Test Units", "UNITS", &[], TEXT),
    f("Low Limit", "LO_LIMIT", &[("OPT_FLAG", 0x50)], REAL),
    f("High Limit", "HI_LIMIT", &[("OPT_FLAG", 0xA0)], REAL),
    f("Starting Value", "START_IN", &[("OPT_FLAG", 0x02)], "number, or blank (shares one STDF flag with Increment)"),
    f("Increment", "INCR_IN", &[("OPT_FLAG", 0x02)], "number, or blank (shares one STDF flag with Starting Value)"),
    f("Input Units", "UNITS_IN", &[], TEXT),
    f("Index Array", "RTN_INDX", &[], LIST),
    f("Result Format", "C_RESFMT", &[], TEXT),
    f("Lo Limit Fmt", "C_LLMFMT", &[], TEXT),
    f("Hi Limit Fmt", "C_HLMFMT", &[], TEXT),
    f("Lo Spec. Limit", "LO_SPEC", &[("OPT_FLAG", 0x04)], REAL),
    f("Hi Spec. Limit", "HI_SPEC", &[("OPT_FLAG", 0x08)], REAL),
    f("Result scale", "RES_SCAL", &[("OPT_FLAG", 0x01)], SCALE),
    f("Lo Limit Scale", "LLM_SCAL", &[], SCALE),
    f("Hi Limit Scale", "HLM_SCAL", &[], SCALE),
];

const FTR: &[Field] = &[
    f("Test Number", "TEST_NUM", &[], NUM),
    f("Head Number", "HEAD_NUM", &[], NUM),
    f("Site Number", "SITE_NUM", &[], NUM),
    f(PASS_FAIL, "", &[("TEST_FLG", 0xC0)], "P, F, or blank for no pass/fail indication"),
    f(ALARMS, "", &[("TEST_FLG", 0x3D)], "any of A U T N X, or blank"),
    f("Vector Name", "VECT_NAM", &[], TEXT),
    f("Timing Set", "TIME_SET", &[], TEXT),
    f("Cycle Count", "CYCL_CNT", &[("OPT_FLAG", 0x01)], "whole number, or blank"),
    f("Relative Addr.", "REL_VADR", &[("OPT_FLAG", 0x02)], "hexadecimal, or blank"),
    f("Repeat Count", "REPT_CNT", &[("OPT_FLAG", 0x04)], "whole number, or blank"),
    f("Failing Bits", "NUM_FAIL", &[("OPT_FLAG", 0x08)], "whole number, or blank"),
    f("X Fail Addr.", "XFAIL_AD", &[("OPT_FLAG", 0x10)], "whole number, or blank (shares one STDF flag with Y Fail Addr.)"),
    f("Y Fail Addr.", "YFAIL_AD", &[("OPT_FLAG", 0x10)], "whole number, or blank (shares one STDF flag with X Fail Addr.)"),
    f("Vector Offset", "VECT_OFF", &[("OPT_FLAG", 0x20)], "whole number, or blank"),
    f("Return Indexes", "RTN_INDX", &[], LIST),
    f("Return States", "RTN_STAT", &[], "hexadecimal states separated by commas, or blank"),
    f("Prog. Indexes", "PGM_INDX", &[], LIST),
    f("Prog. States", "PGM_STAT", &[], "hexadecimal states separated by commas, or blank"),
    f("Failing Pins", "FAIL_PIN", &[], "PMR indexes separated by commas, or blank"),
    f("Vector Op Code", "OP_CODE", &[], TEXT),
    f("Test Text", "TEST_TXT", &[], TEXT),
    f("Alarm ID", "ALARM_ID", &[], TEXT),
    f("Programed Text", "PROG_TXT", &[], TEXT),
    f("Result Text", "RSLT_TXT", &[], TEXT),
    f("Generator Num", "PATG_NUM", &[], "whole number, or blank"),
    f("Comparators", "SPIN_MAP", &[], "comparator numbers separated by commas, or blank"),
];

const PLR: &[Field] = &[
    f("Index Array", "GRP_INDX", &[], LIST),
    f("Mode Array", "GRP_MODE", &[], "hexadecimal modes separated by commas, or blank"),
    f("Radix Array", "GRP_RADX", &[], "B, O, D, H or S, separated by commas, or blank"),
    f("Program State", "PGM_CHAR", &[], ""),
    f("Returned State", "RTN_CHAR", &[], ""),
];

const FAR: &[Field] = &[f("Data File Type", "", &[], ""), f("STDF Version", "STDF_VER", &[], ""), f("ATDF Version", "", &[], ""), f("Scaling Flag", "", &[], "")];

const GDR: &[Field] = &[f("Generic Data", "GEN_DATA", &[], "")];

fn handled(rec: &str) -> Option<&'static [Field]> {
    Some(match rec {
        "PRR" => PRR,
        "TSR" => TSR,
        "PTR" => PTR,
        "MPR" => MPR,
        "FTR" => FTR,
        "PLR" => PLR,
        "FAR" => FAR,
        "GDR" => GDR,
        _ => return None,
    })
}

/// The ATDF field names of a record type that is handled in code, in order.
pub(crate) fn names(rec: &str) -> Vec<&'static str> {
    handled(rec).unwrap_or(&[]).iter().map(|f| f.name).collect()
}

/// A record type's ATDF fields, in order.
pub(crate) fn layout(rec: &str) -> Vec<Field> {
    if let Some(t) = handled(rec) {
        return t.iter().map(|x| f(x.name, x.stdf, x.bits, x.hint)).collect();
    }
    let table = SIMPLE.iter().find(|s| s.0 == rec).map(|s| s.2).unwrap_or(&[]);
    table.iter().map(|a| f(a.atdf, a.stdf, &[], a.kind.hint())).collect()
}

/// The STDF fields behind an ATDF field. A value's "not given" bit in OPT_FLAG or TEST_FLG is left out, so that an issue
/// with such a flag does not mark every value the flag covers.
fn stdf_of(x: &Field) -> Vec<&'static str> {
    if x.stdf.is_empty() {
        x.bits.iter().map(|b| b.0).collect()
    } else {
        vec![x.stdf]
    }
}

/// The other names a field of the STDF view goes by: the ATDF fields it holds.
pub(crate) fn atdf_names(rec: &str, stdf: &str) -> Vec<&'static str> {
    layout(rec).iter().filter(|x| stdf_of(x).contains(&stdf)).map(|x| x.name).collect()
}

/// The other names a field of the ATDF view goes by: the STDF fields that hold it.
pub(crate) fn stdf_names(x: &Field) -> Vec<&'static str> {
    stdf_of(x)
}

/// Whether two field names, each from either format, mean the same value of a record.
pub(crate) fn same_field(rec: &str, a: &str, b: &str) -> bool {
    a == b || atdf_names(rec, a).contains(&b) || atdf_names(rec, b).contains(&a)
}

/// The text of every ATDF field of a record, blank ones included: what writing the record as ATDF gives.
pub(crate) fn texts(rec: &Rec) -> Vec<String> {
    let mut out = atdf::rec_to_fields(rec);
    if rec.is("GDR") {
        return vec![out.join("|")];
    }
    out.resize(layout(rec.kind()).len(), String::new());
    out
}

/// Fields that cannot be edited, with the reason.
pub(crate) fn read_only(rec: &Rec, x: &Field) -> Option<&'static str> {
    if rec.is("FAR") {
        return Some("describes the file's byte order and version");
    }
    let held = rec.idx(x.stdf).map(|i| &rec.fields[i]);
    held.and_then(|h| crate::edit::read_only(rec, h))
}

fn read(rec: &Rec, texts: &[String]) -> (Rec, Report) {
    let mut rep = Report::new("", "");
    let fields: Vec<&str> = texts.iter().map(|s| s.as_str()).collect();
    let out = atdf::read_fields(rec.def.expect("a record with an ATDF form"), &fields, 0, &mut true, &mut rep);
    (out, rep)
}

/// Set an ATDF field to a text. The text is read as an ATDF file's would be, and only the STDF fields and flag bits
/// behind this field are taken from the result. Returns the old and new texts.
pub(crate) fn change(rec: &mut Rec, name: &str, text: &str) -> Result<(String, String), String> {
    if !atdf::has_form(rec) {
        return Err(format!("ATDF has no form for {}", rec.name()));
    }
    let fields = layout(rec.kind());
    let Some(i) = fields.iter().position(|x| x.name == name) else { return Err(format!("{} has no ATDF field {name}", rec.name())) };
    let x = &fields[i];
    if let Some(why) = read_only(rec, x) {
        return Err(format!("{name} cannot be edited: {why}"));
    }
    crate::edit::latin1(text)?;
    // Trailing spaces are dropped from ATDF text; around anything else, spaces mean nothing.
    let is_text = rec.idx(x.stdf).map(|j| matches!(rec.fields[j].ty, Ty::Cn | Ty::Sn) && rec.fields[j].array.is_none()).unwrap_or(false);
    let text = if is_text { text.trim_end() } else { text.trim() };
    let was = texts(rec);
    let old = was[i].clone();
    if text == old {
        return Ok((old.clone(), old));
    }
    // Only what the new text brings is refused: the record may carry findings of its own.
    let (_, before) = read(rec, &was);
    let mut wanted = was;
    wanted[i] = text.to_string();
    let (scratch, after) = read(rec, &wanted);
    let found = |r: &Report, field: &Option<String>, problem: &str| r.issues.iter().any(|b| b.field == *field && b.problem == problem);
    if let Some(e) = after.issues.iter().find(|e| e.severity != Severity::Info && !found(&before, &e.field, &e.problem)) {
        return Err(format!("{}: {}", e.field.as_deref().filter(|f| *f != "-").unwrap_or(name), e.problem));
    }

    let mut out = rec.clone();
    if let Some(j) = out.idx(x.stdf) {
        let h = &out.fields[j];
        let v = scratch.vals[j].clone().unwrap_or_else(|| if h.optional() { missing_val(h) } else { crate::record::placeholder(out.kind(), h).0 });
        let count = h.array.map(|(_, c)| c);
        // A blank value of a field the record leaves out stays left out.
        if !(out.vals[j].is_none() && h.optional() && h.miss != Miss::Bit && v == missing_val(h)) {
            out.vals[j] = Some(v);
        }
        if let Some(c) = count {
            if let Some(n) = scratch.get(c).cloned() {
                out.set(c, n);
            }
        }
    }
    for &(flag, mask) in x.bits {
        let Some(Val::B(read)) = scratch.get(flag) else { continue };
        let mut read = read.first().copied().unwrap_or(0);
        // X and Y Fail Addr., and Starting Value and Increment, share one bit: giving either says the pair is there.
        if !text.is_empty() && ((rec.is("FTR") && flag == "OPT_FLAG" && mask == 0x10) || (rec.is("MPR") && flag == "OPT_FLAG" && mask == 0x02)) {
            read &= !mask;
        }
        let new = match out.get(flag).and_then(|v| v.as_u()) {
            Some(now) => (now as u8 & !mask) | (read & mask),
            // The record leaves the flag out, so every value it covers is blank now, as in the text just read.
            None => read,
        };
        out.set(flag, Val::B(vec![new]));
    }
    crate::record::complete(&mut out, &mut Report::new("", ""));
    for (j, h) in out.fields.iter().enumerate() {
        if out.vals[j] != rec.vals[j] {
            crate::edit::recheck(&out, h.name).map_err(|e| format!("{name}: {e}"))?;
        }
    }
    let new = texts(&out)[i].clone();
    let is_default_scale = text == "0" && x.hint == SCALE;
    if !text.is_empty() && new.is_empty() && !is_default_scale {
        return Err(format!("{name}: the record would not keep this value; a limit scale needs its limit"));
    }
    *rec = out;
    Ok((old, new))
}
