//! Edge cases found by reviewing the code for correctness: inputs that used
//! to panic, lose data, or give a wrong result without any warning.

use bibtui::bib::normalize::ordinals_to_superscript;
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
