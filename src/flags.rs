//! The bits of the flag fields (B*1), as the spec defines them: PART_FLG (PRR), TEST_FLG and PARM_FLG (PTR, MPR, FTR),
//! OPT_FLAG (PTR, MPR, TSR, FTR). Each table is in the record's own section of the spec (STDF V4, and the same in V4-2007).

/// One bit of a flag field.
pub struct Bit {
    pub bit: u8,
    /// What the bit says when it is set (1).
    pub set: &'static str,
    /// For a reserved bit: the value the spec says it must have.
    pub fixed: Option<bool>,
}

const fn b(bit: u8, set: &'static str) -> Bit {
    Bit { bit, set, fixed: None }
}
const fn r(bit: u8, v: bool) -> Bit {
    Bit { bit, set: "reserved", fixed: Some(v) }
}

// TEST_FLG, PTR: all eight bits are defined.
static PTR_TEST_FLG: [Bit; 8] = [
    b(0, "alarm detected during testing"),
    b(1, "RESULT is not valid (test executed, no value taken)"),
    b(2, "test result is unreliable"),
    b(3, "timeout occurred"),
    b(4, "test not executed"),
    b(5, "test aborted"),
    b(6, "test completed with no pass/fail indication"),
    b(7, "test failed"),
];
// TEST_FLG, MPR and FTR: bit 1 is reserved and must be 0.
static MPR_TEST_FLG: [Bit; 8] = [
    b(0, "alarm detected during testing"),
    r(1, false),
    b(2, "test result is unreliable"),
    b(3, "timeout occurred"),
    b(4, "test not executed"),
    b(5, "test aborted"),
    b(6, "test completed with no pass/fail indication"),
    b(7, "test failed"),
];
// PARM_FLG, PTR and MPR.
static PARM_FLG: [Bit; 8] = [
    b(0, "scale error"),
    b(1, "drift error (unstable measurement)"),
    b(2, "oscillation detected"),
    b(3, "measured value higher than the high test limit"),
    b(4, "measured value lower than the low test limit"),
    b(5, "test passed alternate limits"),
    b(6, "a result equal to the low limit is a pass"),
    b(7, "a result equal to the high limit is a pass"),
];
// OPT_FLAG, PTR: bit 1 is reserved and must be 1.
static PTR_OPT_FLAG: [Bit; 8] = [
    b(0, "RES_SCAL is invalid"),
    r(1, true),
    b(2, "no low specification limit"),
    b(3, "no high specification limit"),
    b(4, "LO_LIMIT and LLM_SCAL are invalid"),
    b(5, "HI_LIMIT and HLM_SCAL are invalid"),
    b(6, "no low limit for this test"),
    b(7, "no high limit for this test"),
];
// OPT_FLAG, MPR.
static MPR_OPT_FLAG: [Bit; 8] = [
    b(0, "RES_SCAL is invalid"),
    b(1, "START_IN and INCR_IN are invalid"),
    b(2, "no low specification limit"),
    b(3, "no high specification limit"),
    b(4, "LO_LIMIT and LLM_SCAL are invalid"),
    b(5, "HI_LIMIT and HLM_SCAL are invalid"),
    b(6, "no low limit for this test"),
    b(7, "no high limit for this test"),
];
// OPT_FLAG, TSR: bits 3, 6 and 7 are reserved and must be 1.
static TSR_OPT_FLAG: [Bit; 8] = [
    b(0, "TEST_MIN is invalid"),
    b(1, "TEST_MAX is invalid"),
    b(2, "TEST_TIM is invalid"),
    r(3, true),
    b(4, "TST_SUMS is invalid"),
    b(5, "TST_SQRS is invalid"),
    r(6, true),
    r(7, true),
];
// OPT_FLAG, FTR: bits 6 and 7 are reserved and must be 1.
static FTR_OPT_FLAG: [Bit; 8] = [
    b(0, "CYCL_CNT is invalid"),
    b(1, "REL_VADR is invalid"),
    b(2, "REPT_CNT is invalid"),
    b(3, "NUM_FAIL is invalid"),
    b(4, "XFAIL_AD and YFAIL_AD are invalid"),
    b(5, "VECT_OFF is invalid (the offset is 0)"),
    r(6, true),
    r(7, true),
];
// PART_FLG, PRR: bits 5 to 7 are reserved and must be 0.
static PART_FLG: [Bit; 8] = [
    b(0, "supersedes an earlier part with the same PART_ID"),
    b(1, "supersedes an earlier part with the same X_COORD and Y_COORD"),
    b(2, "abnormal end of testing"),
    b(3, "part failed"),
    b(4, "completed with no pass/fail indication"),
    r(5, false),
    r(6, false),
    r(7, false),
];

/// The bits of a flag field, or None for any other field.
pub fn bits(rec: &str, field: &str) -> Option<&'static [Bit; 8]> {
    Some(match (rec, field) {
        ("PTR", "TEST_FLG") => &PTR_TEST_FLG,
        ("MPR" | "FTR", "TEST_FLG") => &MPR_TEST_FLG,
        ("PTR" | "MPR", "PARM_FLG") => &PARM_FLG,
        ("PTR", "OPT_FLAG") => &PTR_OPT_FLAG,
        ("MPR", "OPT_FLAG") => &MPR_OPT_FLAG,
        ("TSR", "OPT_FLAG") => &TSR_OPT_FLAG,
        ("FTR", "OPT_FLAG") => &FTR_OPT_FLAG,
        ("PRR", "PART_FLG") => &PART_FLG,
        _ => return None,
    })
}

/// The meanings of the bits that are set, in words; "no bits set" if none is.
pub fn describe(table: &[Bit; 8], v: u8) -> String {
    let on: Vec<&str> = table.iter().filter(|x| x.fixed.is_none() && v & (1 << x.bit) != 0).map(|x| x.set).collect();
    if on.is_empty() {
        "no bits set".into()
    } else {
        on.join("; ")
    }
}

/// The first reserved bit that does not have the value the spec requires.
pub fn reserved_wrong(table: &[Bit; 8], v: u8) -> Option<(u8, bool)> {
    table.iter().find_map(|x| x.fixed.filter(|&want| (v & (1 << x.bit) != 0) != want).map(|want| (x.bit, want)))
}

/// The table as JSON for the page: `[[bit, "meaning when set", fixed]]`, fixed being null, 0 or 1.
pub fn json(table: &[Bit; 8]) -> String {
    let rows: Vec<String> = table
        .iter()
        .map(|x| format!("[{},{},{}]", x.bit, crate::report::jstr(x.set), x.fixed.map(|f| (f as u8).to_string()).unwrap_or_else(|| "null".into())))
        .collect();
    format!("[{}]", rows.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_flag_field_in_the_layout_has_a_table() {
        use crate::layout::{fields_of, Ty, RECORDS};
        for d in RECORDS.iter().filter(|d| d.fields.is_some()) {
            for f in fields_of(d).iter().filter(|f| f.ty == Ty::B1 && f.array.is_none() && (f.name.ends_with("FLG") || f.name == "OPT_FLAG")) {
                if f.name == "CONT_FLG" {
                    continue; // a flag of 0 or not 0, not a field of bits
                }
                assert!(bits(d.name, f.name).is_some(), "{} {}", d.name, f.name);
            }
        }
    }

    #[test]
    fn reserved_bits_are_checked() {
        let t = bits("TSR", "OPT_FLAG").unwrap();
        assert_eq!(reserved_wrong(t, 0xC8), None);
        assert_eq!(reserved_wrong(t, 0x00), Some((3, true)));
        assert_eq!(describe(bits("PTR", "TEST_FLG").unwrap(), 0x42), "RESULT is not valid (test executed, no value taken); test completed with no pass/fail indication");
    }
}
