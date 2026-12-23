//! Edge cases found by reviewing the code for correctness: inputs that used
//! to panic, lose data, or give a wrong result without any warning.

use bibtui::bib::citekey::generate_citekey;
use bibtui::bib::dedup::first_surname_in;
use bibtui::bib::model::{Database, Entry, EntryType};
use bibtui::bib::normalize::{escape_underscores, normalize_date, ordinals_to_superscript};
use bibtui::bib::parser::{build_database, parse_bib_file};
use bibtui::util::author::{abbreviate_authors, normalize_author_names};
use bibtui::util::citation::format_citation;
use bibtui::util::export::{export_csl_json, export_ris};
use bibtui::util::latex::render_latex;
use bibtui::util::open::{parse_file_field, serialize_file_field};
use bibtui::util::titlecase::apply_titlecase;
use indexmap::IndexMap;
use pretty_assertions::assert_eq;

fn db(src: &str) -> Database {
    build_database(parse_bib_file(src).unwrap())
}

fn fields(pairs: &[(&str, &str)]) -> IndexMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn article(pairs: &[(&str, &str)]) -> Entry {
    Entry {
        entry_type: EntryType::Article,
        citation_key: "k".into(),
        fields: fields(pairs),
        group_memberships: Vec::new(),
        raw_index: 0,
        dirty: false,
    }
}

fn title(s: &str) -> String {
    let words = |list: &[&str]| -> Vec<String> { list.iter().map(|w| w.to_string()).collect() };
    apply_titlecase(
        s,
        &words(&["MCNP", "OpenMC", "TRIPOLI-4"]),
        &words(&["a", "an", "and", "in", "of", "on", "the", "with"]),
    )
}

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

// ── Citation keys ───────────────────────────────────────────────────────

#[test]
fn auth_ini_with_more_authors_than_characters() {
    let f = fields(&[("author", "Aa, X and Bb, X and Cc, X and Dd, X")]);
    assert_eq!(generate_citekey("[authIni2]", &f), "AB");
    assert_eq!(generate_citekey("[authIni0]", &f), "");
    assert_eq!(generate_citekey("[authIni6]", &f), "AaBbCD");
}

#[test]
fn auth_ini_counts_characters_not_bytes() {
    let f = fields(&[("author", "Öz, X and Émile, X and Cc, X and Dd, X")]);
    assert_eq!(generate_citekey("[authIni4]", &f), "ÖÉCD");
}

// ── File field ──────────────────────────────────────────────────────────

#[test]
fn file_field_keeps_bare_paths_between_other_links() {
    let paths = |s: &str| -> Vec<(String, String)> {
        parse_file_field(s)
            .into_iter()
            .map(|f| (f.path, f.file_type))
            .collect()
    };
    let pdf = |p: &str| (p.to_string(), "PDF".to_string());
    assert_eq!(paths("a.pdf;b.pdf"), [pdf("a.pdf"), pdf("b.pdf")]);
    assert_eq!(paths("a.pdf; :b.pdf:PDF"), [pdf("a.pdf"), pdf("b.pdf")]);
    // Rewriting the field (as adding an attachment does) keeps them all.
    assert_eq!(
        serialize_file_field(&parse_file_field("a.pdf;:b.pdf:PDF")),
        ":a.pdf:PDF;:b.pdf:PDF"
    );
}

// ── Parsing ─────────────────────────────────────────────────────────────

#[test]
fn repeated_field_keeps_the_first_like_bibtex_and_warns() {
    let db = db("@Article{k,\n  title = {First},\n  Title = {Second},\n  year = 2020,\n}\n");
    assert_eq!(db.entries["k"].fields["title"], "First");
    assert_eq!(db.value_warnings.len(), 1, "{:?}", db.value_warnings);
    let warning = &db.value_warnings[0];
    assert_eq!(warning.line, 1);
    assert!(warning.message.contains("title"), "{}", warning.message);
}

// ── Names ───────────────────────────────────────────────────────────────

#[test]
fn normalize_names_wrapped_over_lines() {
    assert_eq!(
        normalize_author_names("John\n  Smith and\n  Jane\tDoe"),
        "Smith, John and Doe, Jane"
    );
}

#[test]
fn list_authors_keep_particles_suffixes_and_braces_together() {
    assert_eq!(abbreviate_authors("Guido van Rossum"), "van Rossum");
    assert_eq!(abbreviate_authors("John Smith Jr."), "Smith");
    assert_eq!(abbreviate_authors(r"Paul Erd{\H o}s"), r"Erd{\H o}s");
    assert_eq!(abbreviate_authors("Jan {van der Berg}"), "{van der Berg}");
    // A name written entirely in lowercase has no particle.
    assert_eq!(abbreviate_authors("john smith"), "smith");
}

#[test]
fn list_authors_show_others_as_et_al() {
    assert_eq!(abbreviate_authors("Smith, J. and others"), "Smith et al.");
}

#[test]
fn both_name_orders_give_the_same_duplicate_key() {
    for (a, b) in [
        ("Guido van Rossum", "van Rossum, Guido"),
        (r"Paul Erd{\H o}s", r"Erd{\H o}s, Paul"),
        ("John Smith Jr.", "Smith, Jr., John"),
        ("john smith", "Smith, John"),
    ] {
        assert_eq!(first_surname_in(a), first_surname_in(b), "{a} / {b}");
    }
}

// ── Title case ──────────────────────────────────────────────────────────

#[test]
fn titlecase_leaves_protected_text_alone() {
    for (input, expected) in [
        (
            "notes on {The MCNP Code} manual",
            "Notes on {The MCNP Code} Manual",
        ),
        ("using pre{MCNP}post tools", "Using Pre{MCNP}post Tools"),
        ("computing $K_{eff}$ values", "Computing $K_{eff}$ Values"),
        ("the $\\Gamma + X$ point", "The $\\Gamma + X$ Point"),
        ("$$A - B$$ terms", "$$A - B$$ Terms"),
        ("writing \\LaTeX documents", "Writing \\LaTeX Documents"),
        (
            "\\emph{In Situ Test} results",
            "\\emph{In Situ Test} Results",
        ),
        ("work of erd{\\H o}s", "Work of Erd{\\H o}s"),
    ] {
        assert_eq!(title(input), expected);
    }
}

#[test]
fn titlecase_still_converts_accented_letters() {
    assert_eq!(title("SCH{\\\"O}N RESULTS"), "Sch{\\\"o}n Results");
    assert_eq!(title("SCH{\\\"{O}}N RESULTS"), "Sch{\\\"{o}}n Results");
    assert_eq!(title("SCH\\\"{O}N RESULTS"), "Sch\\\"{o}n Results");
    assert_eq!(title("S{\\O}REN RESULTS"), "S{\\o}ren Results");
}

#[test]
fn titlecase_sees_through_punctuation() {
    assert_eq!(title("methods (monte carlo)"), "Methods (Monte Carlo)");
    assert_eq!(title("mcnp: a code (openmc)"), "MCNP: a Code (OpenMC)");
    assert_eq!(title("tests (with mcnp) today"), "Tests (with MCNP) Today");
}

#[test]
fn titlecase_ignored_words_may_contain_hyphens() {
    assert_eq!(title("using tripoli-4 today"), "Using TRIPOLI-4 Today");
}

// ── LaTeX display ───────────────────────────────────────────────────────

#[test]
fn latex_commands_match_whole_names() {
    assert_eq!(render_latex(r"$\left(x\right)$"), "(x)");
    assert_eq!(render_latex(r"$a \geqslant b \leq c$"), "a ≥ b ≤ c");
    assert_eq!(render_latex(r"$\leftarrow\infty$"), "←∞");
}

#[test]
fn latex_display_math() {
    assert_eq!(render_latex(r"$$\alpha$$ rays"), "α rays");
    assert_eq!(render_latex(r"$\alpha$$\beta$"), "αβ");
}

#[test]
fn latex_escaped_dollar_is_not_math() {
    assert_eq!(render_latex(r"costs \$5 or \$6"), "costs $5 or $6");
}

#[test]
fn latex_escaped_symbols() {
    assert_eq!(render_latex(r"50\% of a\_b \#1 R\&D"), "50% of a_b #1 R&D");
}

// ── Citations ───────────────────────────────────────────────────────────

#[test]
fn citation_links_are_not_typeset() {
    let e = article(&[("title", "T"), ("url", "https://x.org/~me/a--b\\_c")]);
    assert_eq!(
        format_citation(&e, "IEEEtranN"),
        "\"T\". https://x.org/~me/a--b_c"
    );
    let e = article(&[
        ("title", "T"),
        ("url", r"https://x.org/{\~{}}a$\backslash$b\%20c"),
    ]);
    assert_eq!(
        format_citation(&e, "IEEEtranN"),
        r#""T". https://x.org/~a\b%20c"#
    );
    let e = article(&[("title", "T"), ("doi", "10.1/a--b\\_c")]);
    assert_eq!(
        format_citation(&e, "IEEEtranN"),
        "\"T\". https://doi.org/10.1/a--b_c"
    );
}

#[test]
fn citation_authors_with_particles() {
    let cite = |a: &str| format_citation(&article(&[("author", a)]), "IEEEtranN");
    assert_eq!(cite("Guido van Rossum"), "G. van Rossum.");
    assert_eq!(cite("van Rossum, Guido"), "G. van Rossum.");
    assert_eq!(cite(r"Paul Erd{\H o}s"), "P. Erdős.");
}

#[test]
fn citation_authors_with_others() {
    let cite = |a: &str| format_citation(&article(&[("author", a)]), "IEEEtranN");
    assert_eq!(cite("Smith, J. and others"), "J. Smith et al.");
    assert_eq!(
        cite("A. Bee and C. Dee and others"),
        "A. Bee, C. Dee, et al."
    );
}

// ── Exports ─────────────────────────────────────────────────────────────

#[test]
fn ris_values_stay_on_one_line() {
    let db = db("@Article{k,\n  author = {Smith,\n   Jane},\n  title = {A long\n    title},\n  abstract = {One.\n\n  ER  - two},\n}\n");
    assert_eq!(
        export_ris(&db),
        "TY  - JOUR\nID  - k\nAU  - Smith, Jane\nTI  - A long title\nAB  - One. ER - two\nER  - "
    );
}

#[test]
fn exported_page_ranges() {
    for (pages, start, end) in [
        ("10-1-10-9", "10-1", "10-9"),
        ("10-1--10-9", "10-1", "10-9"),
        ("100–115", "100", "115"),
        ("100---115", "100", "115"),
        ("100 -- 115", "100", "115"),
    ] {
        let ris = export_ris(&db(&format!("@Article{{k,\n  pages = {{{pages}}},\n}}\n")));
        assert!(
            ris.contains(&format!("SP  - {start}\nEP  - {end}\n")),
            "{pages}: {ris}"
        );
    }
}

#[test]
fn exported_name_parts() {
    let db =
        db("@Article{k,\n  author = {Guido van Rossum and John Smith Jr. and Doe, III, Ann},\n}\n");
    let json: serde_json::Value = serde_json::from_str(&export_csl_json(&db).unwrap()).unwrap();
    assert_eq!(
        json[0]["author"],
        serde_json::json!([
            { "family": "van Rossum", "given": "Guido" },
            { "family": "Smith", "given": "John", "suffix": "Jr." },
            { "family": "Doe", "given": "Ann", "suffix": "III" },
        ])
    );
    let ris = export_ris(&db);
    for line in ["van Rossum, Guido", "Smith, John, Jr.", "Doe, Ann, III"] {
        assert!(ris.contains(&format!("AU  - {line}\n")), "{ris}");
    }
}
