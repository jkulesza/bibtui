//! Edge cases found by reviewing the code for correctness: inputs that used
//! to panic, lose data, or give a wrong result without any warning.

use bibtui::bib::normalize::{escape_underscores, normalize_date, ordinals_to_superscript};
use pretty_assertions::assert_eq;

// ── Save actions ────────────────────────────────────────────────────────

#[test]
fn ordinals_next_to_multibyte_characters() {
    // A digit run followed by a multibyte character used to panic.
    for unchanged in ["pages 10–20", "1990–2000", "5µm", "20°C", "1é", "7…", "3’"] {
        assert_eq!(ordinals_to_superscript(unchanged), unchanged);
    }
    assert_eq!(
        ordinals_to_superscript("the 2nd–3rd"),
        r"the 2\textsuperscript{nd}–3\textsuperscript{rd}"
    );
}

#[test]
fn normalize_date_never_invents_a_year() {
    for ambiguous in [
        "12.5.99",
        "3/20",
        "March 15",
        "Mar 5 20",
        "1.2.20201",
        "3/0000",
    ] {
        assert_eq!(normalize_date(ambiguous), ambiguous);
    }
    assert_eq!(normalize_date("12.5.1999"), "1999-05-12");
    assert_eq!(normalize_date("3/2020"), "2020-03");
    assert_eq!(normalize_date("March 15, 2020"), "2020-03-15");
}

#[test]
fn escape_underscores_leaves_display_math_alone() {
    assert_eq!(escape_underscores("$$k_{eff}$$ a_b"), r"$$k_{eff}$$ a\_b");
    // Two adjacent inline formulas are not display math.
    assert_eq!(escape_underscores("$a_1$$b_2$ c_d"), r"$a_1$$b_2$ c\_d");
}
