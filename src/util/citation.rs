//! Citation formatting for the preview popup.
//!
//! Styles:
//! - `IEEEtranN` (IEEE numbered bibliography style, the default)
//! - `slidefooter` (terse author/venue/year for presentation footers; see
//!   [`slidefooter`])
//!
//! Add additional styles by matching on `style` in `format_citation_with()`.

mod slidefooter;

use crate::bib::model::{Entry, EntryType};
use crate::util::latex::render_latex;
use crate::util::titlecase::strip_case_braces;
use indexmap::IndexMap;

/// Built-in style names, as offered in the settings screen.
pub const STYLES: &[&str] = &["IEEEtranN", "slidefooter"];

/// Format `entry` as a bibliography citation using `style`.
/// Unrecognised style names fall back to IEEEtranN.
pub fn format_citation(entry: &Entry, style: &str) -> String {
    format_citation_with(entry, style, &IndexMap::new())
}

/// Like [`format_citation`], with user journal-abbreviation overrides
/// (`save.journal_abbreviations`) for styles that abbreviate journals.
pub fn format_citation_with(
    entry: &Entry,
    style: &str,
    journal_overrides: &IndexMap<String, String>,
) -> String {
    match style.to_lowercase().replace(['-', '_', ' '], "").as_str() {
        "slidefooter" | "slide" | "footer" => {
            slidefooter::format_slidefooter(entry, journal_overrides)
        }
        _ => format_ieeetran(entry),
    }
}

// ── Display helpers ──────────────────────────────────────────────────────────

fn disp(s: &str) -> String {
    strip_case_braces(&render_latex(s))
}

/// A `doi` or `url` for use as a link: braces and LaTeX escapes are removed,
/// but nothing is typeset (`~` and `--` are part of the address).
pub(crate) fn link_field(entry: &Entry, name: &str) -> String {
    let raw = entry.fields.get(name).map(String::as_str).unwrap_or("");
    let mut link = strip_case_braces(raw);
    for (latex, plain) in [
        ("\\textasciitilde ", "~"),
        ("\\textasciitilde", "~"),
        ("$\\sim$", "~"),
        ("$\\backslash$", "\\"),
        ("\\~", "~"),
        ("\\_", "_"),
        ("\\%", "%"),
        ("\\&", "&"),
        ("\\#", "#"),
    ] {
        link = link.replace(latex, plain);
    }
    link.trim().to_string()
}

fn field(entry: &Entry, name: &str) -> String {
    entry.fields.get(name).map(|v| disp(v)).unwrap_or_default()
}

// ── IEEEtranN ───────────────────────────────────────────────────────────────

fn format_ieeetran(entry: &Entry) -> String {
    // Name lists are split on the raw value: display rendering strips the
    // braces that mark a corporate author as a single name.
    let raw_field = |name: &str| entry.fields.get(name).cloned().unwrap_or_default();
    let authors = format_authors_ieee(&raw_field("author"));
    let editor = raw_field("editor");
    let title = field(entry, "title");
    let year = field(entry, "year");

    match &entry.entry_type {
        EntryType::Article => {
            let mut p: Vec<String> = Vec::new();
            push_authors(&mut p, &authors);
            push_quoted_title(&mut p, &title);
            push_nonempty(&mut p, field(entry, "journal"));
            push_vol_no(&mut p, entry);
            push_pages(&mut p, entry);
            push_year_month(&mut p, entry, &year);
            let mut s = p.join(", ");
            push_link(&mut s, entry);
            s
        }

        EntryType::Book | EntryType::Booklet => {
            let mut p: Vec<String> = Vec::new();
            if !authors.is_empty() {
                push_authors(&mut p, &authors);
            } else if !editor.is_empty() {
                p.push(format!("{}, Ed.", format_authors_ieee(&editor)));
            }
            push_nonempty(&mut p, title.clone());
            let edition = field(entry, "edition");
            if !edition.is_empty() {
                p.push(format!("{} ed.", edition));
            }
            let address = field(entry, "address");
            let publisher = field(entry, "publisher");
            if !address.is_empty() && !publisher.is_empty() {
                p.push(format!("{}: {}", address, publisher));
            } else {
                push_nonempty(&mut p, publisher);
            }
            push_nonempty(&mut p, year.clone());
            let mut s = p.join(", ");
            push_link(&mut s, entry);
            s
        }

        EntryType::InProceedings
        | EntryType::InBook
        | EntryType::InCollection
        | EntryType::Proceedings => {
            let mut p: Vec<String> = Vec::new();
            push_authors(&mut p, &authors);
            push_quoted_title(&mut p, &title);
            let booktitle = field(entry, "booktitle");
            if !booktitle.is_empty() {
                p.push(format!("in {}", booktitle));
            }
            push_nonempty(&mut p, field(entry, "address"));
            push_nonempty(&mut p, year.clone());
            push_pages(&mut p, entry);
            let mut s = p.join(", ");
            push_link(&mut s, entry);
            s
        }

        EntryType::TechReport => {
            let mut p: Vec<String> = Vec::new();
            push_authors(&mut p, &authors);
            push_quoted_title(&mut p, &title);
            // IEEEtranN style: "<institution> Tech. Rep. <number>", where the
            // `type` field (if present) replaces the default "Tech. Rep." label.
            let institution = field(entry, "institution");
            let number = field(entry, "number");
            let report_type = field(entry, "type");
            let label = match (report_type.is_empty(), number.is_empty()) {
                (true, true) => String::new(),
                (true, false) => format!("Tech. Rep. {}", number),
                (false, true) => report_type,
                (false, false) => format!("{} {}", report_type, number),
            };
            let inst_label = [institution, label]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            push_nonempty(&mut p, inst_label);
            push_nonempty(&mut p, year.clone());
            let mut s = p.join(", ");
            push_link(&mut s, entry);
            s
        }

        EntryType::PhdThesis => {
            let mut p: Vec<String> = Vec::new();
            push_authors(&mut p, &authors);
            push_quoted_title(&mut p, &title);
            p.push("Ph.D. dissertation".to_string());
            push_nonempty(&mut p, field(entry, "school"));
            push_nonempty(&mut p, field(entry, "address"));
            push_nonempty(&mut p, year.clone());
            let mut s = p.join(", ");
            push_link(&mut s, entry);
            s
        }

        EntryType::MastersThesis => {
            let mut p: Vec<String> = Vec::new();
            push_authors(&mut p, &authors);
            push_quoted_title(&mut p, &title);
            p.push("M.S. thesis".to_string());
            push_nonempty(&mut p, field(entry, "school"));
            push_nonempty(&mut p, field(entry, "address"));
            push_nonempty(&mut p, year.clone());
            let mut s = p.join(", ");
            push_link(&mut s, entry);
            s
        }

        EntryType::Unpublished => {
            let mut p: Vec<String> = Vec::new();
            push_authors(&mut p, &authors);
            push_quoted_title(&mut p, &title);
            push_nonempty(&mut p, field(entry, "note"));
            push_nonempty(&mut p, year.clone());
            let mut s = p.join(", ");
            push_link(&mut s, entry);
            s
        }

        EntryType::Manual => {
            let mut p: Vec<String> = Vec::new();
            if !authors.is_empty() {
                push_authors(&mut p, &authors);
            } else if !editor.is_empty() {
                push_authors(&mut p, &format_authors_ieee(&editor));
            }
            push_quoted_title(&mut p, &title);
            push_nonempty(&mut p, field(entry, "organization"));
            push_nonempty(&mut p, field(entry, "address"));
            push_nonempty(&mut p, year.clone());
            let mut s = p.join(", ");
            push_link(&mut s, entry);
            s
        }

        // Misc and Other(...)
        _ => {
            let mut p: Vec<String> = Vec::new();
            push_authors(&mut p, &authors);
            push_quoted_title(&mut p, &title);
            let how = field(entry, "howpublished");
            push_nonempty(&mut p, how.clone());
            push_nonempty(&mut p, year.clone());
            push_nonempty(&mut p, field(entry, "note"));
            let mut s = p.join(", ");
            push_link(&mut s, entry);
            s
        }
    }
}

// ── Part helpers ─────────────────────────────────────────────────────────────

fn push_nonempty(p: &mut Vec<String>, s: String) {
    if !s.is_empty() {
        p.push(s);
    }
}

fn push_authors(p: &mut Vec<String>, authors: &str) {
    if !authors.is_empty() {
        p.push(authors.to_string());
    }
}

fn push_quoted_title(p: &mut Vec<String>, title: &str) {
    if !title.is_empty() {
        p.push(format!("\"{}\"", title));
    }
}

fn push_vol_no(p: &mut Vec<String>, entry: &Entry) {
    let vol = field(entry, "volume");
    let num = field(entry, "number");
    if !vol.is_empty() {
        p.push(format!("vol. {}", vol));
    }
    if !num.is_empty() {
        p.push(format!("no. {}", num));
    }
}

fn push_pages(p: &mut Vec<String>, entry: &Entry) {
    let pages = field(entry, "pages");
    if !pages.is_empty() {
        p.push(format!("pp. {}", pages));
    }
}

fn push_year_month(p: &mut Vec<String>, entry: &Entry, year: &str) {
    let month = field(entry, "month");
    if !month.is_empty() && !year.is_empty() {
        p.push(format!("{} {}", abbrev_month(&month), year));
    } else if !year.is_empty() {
        p.push(year.to_string());
    }
}

/// Append a DOI link (preferred) or URL to the citation, or terminate it with
/// a period when there is neither.
///
/// DOI is formatted as `https://doi.org/{doi}` and takes precedence over the `url` field.
/// No period follows the link: pasted into a document or browser, a trailing
/// period is easily taken as part of the URL and breaks it.
fn push_link(s: &mut String, entry: &Entry) {
    let doi = link_field(entry, "doi");
    let url = link_field(entry, "url");

    let link_url = if !doi.is_empty() {
        let raw = doi.trim();
        if raw.starts_with("http://") || raw.starts_with("https://") {
            raw.to_string()
        } else {
            format!("https://doi.org/{}", raw)
        }
    } else if !url.is_empty() {
        url
    } else {
        terminate(s);
        return;
    };

    // Ensure the body ends cleanly before appending the link.
    match s.chars().last() {
        Some(',') => {
            s.pop();
        }
        Some('.') | Some('?') | Some('!') => {}
        _ => {}
    }

    s.push_str(&format!(". {}", link_url));
}

/// Ensure the string ends with a period (adds one if missing, replaces trailing comma).
fn terminate(s: &mut String) {
    match s.chars().last() {
        Some('.') | Some('?') | Some('!') => {}
        Some(',') => {
            s.pop();
            s.push('.');
        }
        _ => {
            s.push('.');
        }
    }
}

// ── Author formatting ────────────────────────────────────────────────────────

/// Format a raw BibTeX name list. A brace-protected name (an organization)
/// is shown whole rather than reduced to initials and a surname.
fn format_authors_ieee(raw: &str) -> String {
    let mut authors = crate::util::author::split_name_list(raw);
    let listed = authors.len();
    authors.retain(|a| !crate::util::author::is_others(a));
    let has_others = authors.len() < listed;
    let one = |a: &str| match crate::util::author::literal_name(a) {
        Some(literal) => disp(literal),
        None => format_single_ieee(a),
    };

    if authors.len() > 6 {
        return format!("{} et al.", one(authors[0]));
    }

    let fmt: Vec<String> = authors.iter().map(|a| one(a)).collect();

    if has_others && !fmt.is_empty() {
        let comma = if fmt.len() > 1 { "," } else { "" };
        return format!("{}{comma} et al.", fmt.join(", "));
    }

    match fmt.len() {
        0 => String::new(),
        1 => fmt[0].clone(),
        2 => format!("{} and {}", fmt[0], fmt[1]),
        _ => {
            let head = fmt[..fmt.len() - 1].join(", ");
            format!(
                "{}, and {}",
                head,
                fmt.last().expect("fmt.len() >= 3 in this arm")
            )
        }
    }
}

/// Join initials, surname and optional suffix as "F. M. Last[, Suffix]".
fn assemble_ieee(given: &str, last: &str, suffix: &str) -> String {
    let initials = build_initials(given);
    let mut out = if initials.is_empty() {
        last.to_string()
    } else {
        format!("{} {}", initials, last)
    };
    if !suffix.is_empty() {
        out.push_str(", ");
        out.push_str(suffix);
    }
    out
}

/// Format one author name as "F. M. Last" (with ", Suffix" appended if present).
fn format_single_ieee(author: &str) -> String {
    let name = crate::util::author::split_person(author);
    assemble_ieee(
        &disp(&name.given),
        &disp(&name.surname),
        &disp(&name.suffix),
    )
}

/// Turn "John Andrew" → "J. A.".  Lowercase particles (von, van, de…) are skipped.
fn build_initials(given: &str) -> String {
    given
        .split_whitespace()
        .filter_map(|w| {
            let c = w.chars().next()?;
            if c.is_lowercase() {
                None
            } else {
                Some(format!("{}.", c))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The month as IEEE abbreviates it. Every month name in the text is
/// shortened (`June/July`, `10 March`); text without one is kept as it is.
fn abbrev_month(month: &str) -> String {
    const MONTHS: [(&str, &str); 12] = [
        ("january", "Jan."),
        ("february", "Feb."),
        ("march", "Mar."),
        ("april", "Apr."),
        ("may", "May"),
        ("june", "Jun."),
        ("july", "Jul."),
        ("august", "Aug."),
        ("september", "Sep."),
        ("october", "Oct."),
        ("november", "Nov."),
        ("december", "Dec."),
    ];
    let month = month.trim();
    if let Some((_, short)) = month
        .parse::<usize>()
        .ok()
        .and_then(|n| MONTHS.get(n.checked_sub(1)?))
    {
        return short.to_string();
    }
    let mut out = String::new();
    let mut rest = month;
    while !rest.is_empty() {
        let word_end = rest
            .find(|c: char| !c.is_alphabetic())
            .unwrap_or(rest.len());
        let (word, after) = rest.split_at(word_end);
        let lower = word.to_lowercase();
        let known = MONTHS.iter().find(|(name, _)| {
            lower == name[..3] || lower == "sept" && *name == "september" || lower == *name
        });
        let after = match known {
            Some((_, short)) => {
                out.push_str(short);
                after.strip_prefix('.').unwrap_or(after)
            }
            None => {
                out.push_str(word);
                after
            }
        };
        let gap = after.find(char::is_alphabetic).unwrap_or(after.len());
        out.push_str(&after[..gap]);
        rest = &after[gap..];
    }
    out
}

// ── Tests ────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_author_last_first() {
        assert_eq!(format_authors_ieee("Smith, John A."), "J. A. Smith");
    }

    #[test]
    fn test_author_first_last() {
        assert_eq!(format_authors_ieee("John Smith"), "J. Smith");
    }

    #[test]
    fn test_author_suffix_forms() {
        assert_eq!(format_authors_ieee("Doe, III, John"), "J. Doe, III");
        assert_eq!(format_authors_ieee("Doe, John, Jr."), "J. Doe, Jr.");
        assert_eq!(format_authors_ieee("John Doe III"), "J. Doe, III");
        assert_eq!(
            format_authors_ieee("Doe, Jr., John A. and Smith, Alice"),
            "J. A. Doe, Jr. and A. Smith"
        );
    }

    #[test]
    fn test_two_authors() {
        assert_eq!(
            format_authors_ieee("Smith, Alice and Jones, Bob"),
            "A. Smith and B. Jones"
        );
    }

    #[test]
    fn test_three_authors() {
        assert_eq!(
            format_authors_ieee("Smith, Alice and Jones, Bob and Brown, Carol"),
            "A. Smith, B. Jones, and C. Brown"
        );
    }

    #[test]
    fn test_abbrev_month() {
        assert_eq!(abbrev_month("jan"), "Jan.");
        assert_eq!(abbrev_month("december"), "Dec.");
        assert_eq!(abbrev_month("may"), "May");
    }

    // ── Helper ────────────────────────────────────────────────────────────────

    use crate::bib::model::{Entry, EntryType};
    use indexmap::IndexMap;

    fn make_entry(entry_type: EntryType, fields: &[(&str, &str)]) -> Entry {
        let mut map = IndexMap::new();
        for (k, v) in fields {
            map.insert(k.to_string(), v.to_string());
        }
        Entry {
            entry_type,
            citation_key: "k".into(),
            fields: map,
            group_memberships: vec![],
            raw_index: 0,
            dirty: false,
        }
    }

    // ── format_citation tests ─────────────────────────────────────────────────

    #[test]
    fn test_format_book() {
        let entry = make_entry(
            EntryType::Book,
            &[
                ("author", "Knuth, Donald E."),
                ("title", "The Art of Computer Programming"),
                ("publisher", "Addison-Wesley"),
                ("year", "1997"),
            ],
        );
        let result = format_citation(&entry, "ieee");
        assert!(result.contains("Knuth"), "result: {}", result);
        assert!(
            result.contains("The Art of Computer Programming"),
            "result: {}",
            result
        );
        assert!(result.contains("Addison-Wesley"), "result: {}", result);
        assert!(result.contains("1997"), "result: {}", result);
    }

    #[test]
    fn test_format_book_editor() {
        let entry = make_entry(
            EntryType::Book,
            &[
                ("editor", "Jones, Bob"),
                ("title", "Collected Works"),
                ("publisher", "Pub"),
                ("year", "2000"),
            ],
        );
        let result = format_citation(&entry, "ieee");
        assert!(result.contains("Jones"), "result: {}", result);
        assert!(result.contains("Ed."), "result: {}", result);
    }

    #[test]
    fn test_ieee_corporate_author_shown_whole() {
        assert_eq!(
            format_authors_ieee("{National Aeronautics and Space Administration}"),
            "National Aeronautics and Space Administration"
        );
        assert_eq!(
            format_authors_ieee("{Bell and Howell} and Smith, John A."),
            "Bell and Howell and J. A. Smith"
        );
        let entry = make_entry(
            EntryType::TechReport,
            &[
                ("author", "{National Aeronautics and Space Administration}"),
                ("title", "Report"),
                ("institution", "NASA"),
                ("year", "2000"),
            ],
        );
        let result = format_citation(&entry, "ieee");
        assert!(
            result.contains("National Aeronautics and Space Administration"),
            "result: {}",
            result
        );
    }

    #[test]
    fn test_format_book_with_address() {
        let entry = make_entry(
            EntryType::Book,
            &[
                ("author", "Smith, Jane"),
                ("title", "A Book"),
                ("address", "New York"),
                ("publisher", "Press"),
                ("year", "2020"),
            ],
        );
        let result = format_citation(&entry, "ieee");
        assert!(result.contains("New York: Press"), "result: {}", result);
    }

    #[test]
    fn test_format_citation_dispatches_slidefooter() {
        let entry = make_entry(
            EntryType::TechReport,
            &[
                ("author", "Smith, Jane"),
                ("institution", "Los Alamos National Laboratory"),
                ("number", "LA-UR-1"),
                ("year", "2020"),
            ],
        );
        let want = "Smith, LANL LA-UR-1, 2020";
        assert_eq!(format_citation(&entry, "slidefooter"), want);
        assert_eq!(format_citation(&entry, "Slide-Footer"), want);
        assert_eq!(format_citation(&entry, "slide_footer"), want);
        // Unknown names still fall back to IEEEtranN.
        assert!(format_citation(&entry, "nope").contains("Tech. Rep."));
        for s in STYLES {
            assert!(!format_citation(&entry, s).is_empty());
        }
    }

    #[test]
    fn test_format_techreport() {
        let entry = make_entry(
            EntryType::TechReport,
            &[
                ("author", "Smith, Jane"),
                ("title", "A Report"),
                ("institution", "MIT"),
                ("number", "TR-42"),
                ("year", "2020"),
            ],
        );
        let result = format_citation(&entry, "ieee");
        assert!(
            result.contains(", MIT Tech. Rep. TR-42, 2020"),
            "result: {}",
            result
        );
    }

    #[test]
    fn test_format_techreport_with_type() {
        let entry = make_entry(
            EntryType::TechReport,
            &[
                ("author", "Smith, Jane"),
                ("title", "A Report"),
                ("institution", "MIT"),
                ("number", "42"),
                ("type", "Technical Memorandum"),
                ("year", "2020"),
            ],
        );
        let result = format_citation(&entry, "ieee");
        assert!(
            result.contains(", MIT Technical Memorandum 42, 2020"),
            "result: {}",
            result
        );
    }

    #[test]
    fn test_format_techreport_lanl_issue_62() {
        let entry = make_entry(
            EntryType::TechReport,
            &[
                ("author", "Sokolowsky, S. J. and Kulesza, J. A."),
                (
                    "title",
                    "Nuclear Weapons Effects Nomogram Python Application",
                ),
                ("institution", "Los Alamos National Laboratory"),
                ("number", "LA-UR-24-28595"),
                ("year", "2024"),
            ],
        );
        let result = format_citation(&entry, "ieee");
        assert!(
            result.contains("Los Alamos National Laboratory Tech. Rep. LA-UR-24-28595, 2024"),
            "result: {}",
            result
        );
    }

    #[test]
    fn test_format_techreport_type_without_number() {
        let entry = make_entry(
            EntryType::TechReport,
            &[
                ("title", "A Report"),
                ("institution", "MIT"),
                ("type", "White Paper"),
                ("year", "2020"),
            ],
        );
        let result = format_citation(&entry, "ieee");
        assert!(
            result.contains("MIT White Paper, 2020"),
            "result: {}",
            result
        );
    }

    #[test]
    fn test_format_inproceedings() {
        let entry = make_entry(
            EntryType::InProceedings,
            &[
                ("author", "Smith, Jane"),
                ("title", "A Paper"),
                ("booktitle", "Proc. of ICML"),
                ("year", "2020"),
                ("pages", "1--10"),
            ],
        );
        let result = format_citation(&entry, "ieee");
        assert!(result.contains("in Proc. of ICML"), "result: {}", result);
        // render_latex converts -- to en-dash (–), so check for "pp. 1"
        assert!(result.contains("pp. 1"), "result: {}", result);
    }

    #[test]
    fn test_format_phdthesis() {
        let entry = make_entry(
            EntryType::PhdThesis,
            &[
                ("author", "Smith, Jane"),
                ("title", "My Dissertation"),
                ("school", "MIT"),
                ("year", "2020"),
            ],
        );
        let result = format_citation(&entry, "ieee");
        assert!(result.contains("Ph.D. dissertation"), "result: {}", result);
        assert!(result.contains("MIT"), "result: {}", result);
    }

    #[test]
    fn test_format_mastersthesis() {
        let entry = make_entry(
            EntryType::MastersThesis,
            &[
                ("author", "Smith, Jane"),
                ("title", "My Thesis"),
                ("school", "Stanford"),
                ("year", "2021"),
            ],
        );
        let result = format_citation(&entry, "ieee");
        assert!(result.contains("M.S. thesis"), "result: {}", result);
        assert!(result.contains("Stanford"), "result: {}", result);
    }

    #[test]
    fn test_format_unpublished() {
        let entry = make_entry(
            EntryType::Unpublished,
            &[
                ("author", "Smith, Jane"),
                ("title", "Draft Paper"),
                ("note", "Unpublished manuscript"),
                ("year", "2022"),
            ],
        );
        let result = format_citation(&entry, "ieee");
        assert!(
            result.contains("Unpublished manuscript"),
            "result: {}",
            result
        );
    }

    #[test]
    fn test_format_misc() {
        let entry = make_entry(
            EntryType::Misc,
            &[
                ("author", "Smith, Jane"),
                ("title", "A Dataset"),
                ("howpublished", "Available online"),
                ("year", "2023"),
            ],
        );
        let result = format_citation(&entry, "ieee");
        assert!(result.contains("Available online"), "result: {}", result);
    }

    #[test]
    fn test_format_manual() {
        let entry = make_entry(
            EntryType::Manual,
            &[
                ("author", "Smith, Jane"),
                ("title", "User Manual"),
                ("organization", "ACME"),
                ("year", "2020"),
            ],
        );
        let result = format_citation(&entry, "ieee");
        assert!(result.contains("User Manual"), "result: {}", result);
        assert!(result.contains("ACME"), "result: {}", result);
    }

    #[test]
    fn test_format_article_with_vol_no() {
        let entry = make_entry(
            EntryType::Article,
            &[
                ("author", "Smith, Jane"),
                ("title", "Article"),
                ("journal", "Nature"),
                ("volume", "42"),
                ("number", "3"),
                ("pages", "100--110"),
                ("year", "2020"),
            ],
        );
        let result = format_citation(&entry, "ieee");
        assert!(result.contains("vol. 42"), "result: {}", result);
        assert!(result.contains("no. 3"), "result: {}", result);
        // render_latex converts -- to en-dash (–), so check for "pp. 100"
        assert!(result.contains("pp. 100"), "result: {}", result);
    }

    #[test]
    fn test_format_article_with_month() {
        let entry = make_entry(
            EntryType::Article,
            &[
                ("author", "Smith, Jane"),
                ("title", "Article"),
                ("journal", "Nature"),
                ("year", "2020"),
                ("month", "jan"),
            ],
        );
        let result = format_citation(&entry, "ieee");
        assert!(result.contains("Jan. 2020"), "result: {}", result);
    }

    #[test]
    fn test_format_with_doi() {
        let entry = make_entry(
            EntryType::Article,
            &[
                ("author", "Smith, Jane"),
                ("title", "Article"),
                ("journal", "Nature"),
                ("year", "2020"),
                ("doi", "10.1234/test"),
            ],
        );
        let result = format_citation(&entry, "ieee");
        assert!(
            result.ends_with(". https://doi.org/10.1234/test"),
            "result: {}",
            result
        );
    }

    #[test]
    fn test_format_with_url() {
        let entry = make_entry(
            EntryType::Article,
            &[
                ("author", "Smith, Jane"),
                ("title", "Article"),
                ("journal", "Nature"),
                ("year", "2020"),
                ("url", "https://example.com"),
            ],
        );
        let result = format_citation(&entry, "ieee");
        assert!(
            result.ends_with(". https://example.com"),
            "result: {}",
            result
        );
    }

    #[test]
    fn test_format_doi_takes_precedence_over_url() {
        let entry = make_entry(
            EntryType::Article,
            &[
                ("author", "Smith, Jane"),
                ("title", "Article"),
                ("journal", "Nature"),
                ("year", "2020"),
                ("doi", "10.1234/x"),
                ("url", "https://example.com"),
            ],
        );
        let result = format_citation(&entry, "ieee");
        assert!(result.contains("doi.org"), "result: {}", result);
        assert!(!result.contains("example.com"), "result: {}", result);
    }

    #[test]
    fn test_format_many_authors() {
        let authors = (0..7)
            .map(|i| format!("Author{}, A{}", i, i))
            .collect::<Vec<_>>()
            .join(" and ");
        let entry = make_entry(
            EntryType::Article,
            &[
                ("author", &authors),
                ("title", "Article"),
                ("journal", "Nature"),
                ("year", "2020"),
            ],
        );
        let result = format_citation(&entry, "ieee");
        assert!(result.contains("et al."), "result: {}", result);
    }

    #[test]
    fn test_format_citation_style_case_insensitive() {
        let entry = make_entry(
            EntryType::Article,
            &[
                ("author", "Smith, Jane"),
                ("title", "Article"),
                ("journal", "Nature"),
                ("year", "2020"),
            ],
        );
        let r1 = format_citation(&entry, "IEEEtranN");
        let r2 = format_citation(&entry, "ieee");
        assert!(!r1.is_empty(), "IEEEtranN result should be non-empty");
        assert!(!r2.is_empty(), "ieee result should be non-empty");
    }

    #[test]
    fn test_abbrev_month_all() {
        // By full name
        assert_eq!(abbrev_month("january"), "Jan.");
        assert_eq!(abbrev_month("february"), "Feb.");
        assert_eq!(abbrev_month("march"), "Mar.");
        assert_eq!(abbrev_month("april"), "Apr.");
        assert_eq!(abbrev_month("may"), "May");
        assert_eq!(abbrev_month("june"), "Jun.");
        assert_eq!(abbrev_month("july"), "Jul.");
        assert_eq!(abbrev_month("august"), "Aug.");
        assert_eq!(abbrev_month("september"), "Sep.");
        assert_eq!(abbrev_month("october"), "Oct.");
        assert_eq!(abbrev_month("november"), "Nov.");
        assert_eq!(abbrev_month("december"), "Dec.");
        // By abbreviation
        assert_eq!(abbrev_month("feb"), "Feb.");
        assert_eq!(abbrev_month("sep"), "Sep.");
        assert_eq!(abbrev_month("sept"), "Sep.");
        // Unknown
        assert_eq!(abbrev_month("Spring"), "Spring");
        // Several months, days and numbers
        assert_eq!(abbrev_month("June/July"), "Jun./Jul.");
        assert_eq!(abbrev_month("Jan.--Feb."), "Jan.--Feb.");
        assert_eq!(abbrev_month("10 march"), "10 Mar.");
        assert_eq!(abbrev_month("6"), "Jun.");
        assert_eq!(abbrev_month("13"), "13");
    }
}
