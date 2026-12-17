//! Problems of one type are counted together.

use stdf_tools::report::{Action, Report, Severity};

fn add(r: &mut Report, rec: &str, problem: &str) {
    r.add(Severity::Warning, Some(1), rec, Some("OPT_FLAG"), "-", problem.to_string(), Action::Corrected, None);
}

#[test]
fn one_problem_with_different_values_is_one_type() {
    let mut r = Report::new("f", "STDF");
    add(&mut r, "PTR", "bit 1 is 0x0A in \"a\", 12.5 wanted");
    add(&mut r, "PTR", "bit 1 is 0xFF in \"bc\", 3 wanted");
    add(&mut r, "MPR", "bit 1 is 0xFF in \"bc\", 3 wanted");
    add(&mut r, "PTR", "something else");
    assert_eq!(r.types(), (vec![0, 0, 1, 2], vec![2, 1, 1]));
    assert!(r.to_json().contains("\"type\": 2"));
}

#[test]
fn the_text_report_counts_a_long_run() {
    let mut r = Report::new("f", "STDF");
    for i in 0..100 {
        add(&mut r, "PTR", &format!("value {i} is wrong"));
    }
    add(&mut r, "MPR", "value 7 is wrong");
    let text = r.to_text();
    assert_eq!(text.matches(" is wrong").count(), 4, "{text}");
    assert!(text.contains("... 97 more like this"), "{text}");
    assert_eq!(r.to_json().matches(" is wrong").count(), 101);
}
