use nucleo_matcher::pattern::{Atom, AtomKind, CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};

use super::index::SearchDocument;
use crate::bib::model::Entry;

pub struct SearchEngine {
    matcher: Matcher,
}

impl Default for SearchEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl SearchEngine {
    pub fn new() -> Self {
        SearchEngine {
            matcher: Matcher::new(Config::DEFAULT.match_paths()),
        }
    }

    /// Search entries with a query string. Returns indices of matching entries
    /// along with their scores, sorted by score descending.
    ///
    /// Supports field-specific syntax: "author:Kulesza" searches only the author field.
    /// "has:file" and "missing:file" (or "-has:file") test whether a field has a value.
    pub fn search(&mut self, entries: &[&Entry], query: &str) -> Vec<(usize, u32)> {
        if query.is_empty() {
            return entries.iter().enumerate().map(|(i, _)| (i, 0)).collect();
        }

        let query = CompiledQuery::new(query);
        let mut results = Vec::new();
        let mut buf = Vec::new();
        for (idx, entry) in entries.iter().enumerate() {
            if let Some(score) = query.score_entry(entry, &mut self.matcher, &mut buf) {
                results.push((idx, score));
            }
        }
        results.sort_by_key(|&(_, score)| std::cmp::Reverse(score));
        results
    }
}

pub(super) struct CompiledQuery {
    terms: Vec<CompiledTerm>,
}

struct CompiledTerm {
    term: QueryTerm,
    pattern: Pattern,
    /// Finds the term as written, `MCNP:` or `Fe:Cr`, when what precedes the
    /// colon is not a field of the entry.
    literal: Option<Pattern>,
}

/// Fields that `name:` always refers to. Any other name may be a custom field
/// or just a word followed by a colon.
const KNOWN_FIELDS: &[&str] = &[
    "abstract",
    "address",
    "annote",
    "author",
    "booktitle",
    "chapter",
    "citation_key",
    "citekey",
    "comment",
    "crossref",
    "date",
    "doi",
    "edition",
    "editor",
    "entrytype",
    "eprint",
    "file",
    "groups",
    "howpublished",
    "institution",
    "isbn",
    "issn",
    "journal",
    "key",
    "keywords",
    "month",
    "note",
    "number",
    "organization",
    "pages",
    "publisher",
    "school",
    "series",
    "title",
    "type",
    "url",
    "volume",
    "year",
];

/// A pattern matching `text` as a contiguous phrase, without regard to case.
fn phrase_pattern(text: &str) -> Pattern {
    let mut pattern = Pattern::default();
    pattern.atoms.push(Atom::new(
        text,
        CaseMatching::Ignore,
        Normalization::Smart,
        AtomKind::Substring,
        false,
    ));
    pattern
}

impl CompiledQuery {
    pub fn new(query: &str) -> Self {
        let terms = parse_query(query)
            .into_iter()
            .map(|term| {
                let pattern = if term.quoted {
                    phrase_pattern(&term.text)
                } else {
                    Pattern::new(
                        &term.text,
                        CaseMatching::Ignore,
                        Normalization::Smart,
                        AtomKind::Fuzzy,
                    )
                };
                CompiledTerm {
                    literal: term.literal.as_deref().map(phrase_pattern),
                    term,
                    pattern,
                }
            })
            .collect();
        Self { terms }
    }

    pub fn score(
        &self,
        document: &SearchDocument,
        matcher: &mut Matcher,
        buf: &mut Vec<char>,
    ) -> Option<u32> {
        self.score_values(|field| document.get(field), matcher, buf)
    }

    fn score_entry(
        &self,
        entry: &Entry,
        matcher: &mut Matcher,
        buf: &mut Vec<char>,
    ) -> Option<u32> {
        // Qualified queries borrow only their fields. Avoid indexing or copying
        // large unrelated abstracts on the synchronous path.
        let all = self
            .terms
            .iter()
            .any(|t| t.term.field.is_none() || t.literal.is_some())
            .then(|| build_search_string(entry, None));
        self.score_values(
            |field| match field {
                None => all.as_deref().unwrap_or_default(),
                Some("entrytype" | "type") => entry.entry_type.display_name(),
                Some("citation_key" | "key" | "citekey") => &entry.citation_key,
                Some(name) => entry
                    .fields
                    .get(name)
                    .map(String::as_str)
                    .unwrap_or_default(),
            },
            matcher,
            buf,
        )
    }

    fn score_values<'a>(
        &self,
        value: impl Fn(Option<&str>) -> &'a str,
        matcher: &mut Matcher,
        buf: &mut Vec<char>,
    ) -> Option<u32> {
        let mut total = 0u32;
        for CompiledTerm {
            term,
            pattern,
            literal,
        } in &self.terms
        {
            let haystack = value(term.field.as_deref());
            if let (true, Some(literal)) = (haystack.is_empty(), literal) {
                let score = literal.score(Utf32Str::new(value(None), buf), matcher)?;
                total = total.saturating_add(score);
                continue;
            }
            if term.text.is_empty() {
                return None;
            }
            if let Some(wanted) = term.presence {
                if field_is_present(&term.text, haystack) != wanted {
                    return None;
                }
                continue;
            }
            if haystack.is_empty() {
                return None;
            }
            total = total.saturating_add(pattern.score(Utf32Str::new(haystack, buf), matcher)?);
        }
        Some(total)
    }
}

/// Whether a field with this value counts as present for `has:`/`missing:`:
/// it is not blank, and a `file` field names at least one path.
fn field_is_present(name: &str, value: &str) -> bool {
    if name == "file" {
        !crate::util::open::parse_file_field(value).is_empty()
    } else {
        !value.trim().is_empty()
    }
}

/// A search term to highlight in displayed results: its literal text, and
/// the field it is restricted to when the query qualified it (`title:foo`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HighlightTerm {
    pub field: Option<String>,
    pub text: String,
}

/// The literal text to highlight in the results for `query` (matched
/// case-insensitively). Highlighting is exact, not fuzzy: the query's
/// unqualified words are highlighted only as the whole phrase they form
/// together (`variance reduction` highlights "variance reduction", never
/// "variance" or "reduction" alone). Each `field:` term is its own phrase,
/// restricted to that field.
pub fn highlight_terms(query: &str) -> Vec<HighlightTerm> {
    let mut phrase: Vec<String> = Vec::new();
    let mut qualified: Vec<HighlightTerm> = Vec::new();
    for term in parse_query(query) {
        if let (true, Some(literal)) = (term.text.is_empty(), term.literal) {
            phrase.push(literal); // `MCNP:` in `MCNP: A General Code`
            continue;
        }
        if term.text.is_empty() || term.presence.is_some() {
            continue;
        }
        match term.field {
            None => phrase.push(term.text),
            Some(field) => qualified.push(HighlightTerm {
                field: Some(field),
                text: term.text,
            }),
        }
    }
    let mut terms = Vec::with_capacity(qualified.len() + 1);
    if !phrase.is_empty() {
        terms.push(HighlightTerm {
            field: None,
            text: phrase.join(" "),
        });
    }
    terms.extend(qualified);
    terms
}

#[derive(Debug, PartialEq, Eq)]
struct QueryTerm {
    field: Option<String>,
    text: String,
    quoted: bool,
    /// Set for `has:name` (true) and `missing:name` (false): the term tests
    /// only whether `field` has a value. `field` and `text` are both the name.
    presence: Option<bool>,
    /// The whole term when `field` may not be meant as one.
    literal: Option<String>,
}

/// Whether a qualifier tests field presence, and for which outcome.
fn presence_qualifier(qualifier: &str) -> Option<bool> {
    match qualifier.to_lowercase().as_str() {
        "has" | "-missing" => Some(true),
        "missing" | "-has" => Some(false),
        _ => None,
    }
}

/// Whitespace separates AND terms; double quotes retain a contiguous phrase.
/// An unfinished quote consumes the rest, permitting incremental typing.
/// Unknown qualifiers are custom field names, or plain text in entries without
/// such a field. URLs remain unqualified text.
fn parse_query(query: &str) -> Vec<QueryTerm> {
    let mut tokens = Vec::new();
    let mut token = String::new();
    let mut in_quote = false;
    let mut quoted = false;
    let mut chars = query.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\"' => {
                in_quote = !in_quote;
                quoted = true;
            }
            '\\' if in_quote && matches!(chars.peek(), Some('\"' | '\\')) => {
                if let Some(escaped) = chars.next() {
                    token.push(escaped);
                }
            }
            c if c.is_whitespace() && !in_quote => {
                if !token.is_empty() {
                    tokens.push((std::mem::take(&mut token), quoted));
                }
                quoted = false;
            }
            c => token.push(c),
        }
    }
    if !token.is_empty() {
        tokens.push((token, quoted));
    }
    tokens
        .into_iter()
        .map(|(text, quoted)| {
            if let Some((field, value)) = text.split_once(':') {
                if let Some(wanted) = presence_qualifier(field) {
                    let name = value.to_lowercase();
                    return QueryTerm {
                        field: Some(name.clone()),
                        text: name,
                        quoted,
                        presence: Some(wanted),
                        literal: None,
                    };
                }
                if !field.is_empty()
                    && !value.starts_with("//")
                    && field.chars().all(|c| c.is_alphanumeric() || c == '_')
                {
                    let known = KNOWN_FIELDS.contains(&field.to_lowercase().as_str());
                    return QueryTerm {
                        literal: (!known).then(|| text.clone()),
                        field: Some(field.to_lowercase()),
                        text: value.into(),
                        quoted,
                        presence: None,
                    };
                }
            }
            QueryTerm {
                field: None,
                text,
                quoted,
                presence: None,
                literal: None,
            }
        })
        .collect()
}

/// Build a search string from an entry, optionally filtering to a specific field.
fn build_search_string(entry: &Entry, field_filter: Option<&str>) -> String {
    if let Some(field) = field_filter {
        if field == "entrytype" || field == "type" {
            return entry.entry_type.display_name().to_string();
        }
        if field == "key" || field == "citation_key" || field == "citekey" {
            return entry.citation_key.clone();
        }
        return entry.fields.get(field).cloned().unwrap_or_default();
    }

    // Default: concatenate all searchable fields
    let mut parts = Vec::new();
    parts.push(entry.entry_type.display_name().to_string());
    parts.push(entry.citation_key.clone());
    for value in entry.fields.values() {
        parts.push(value.clone());
    }
    parts.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bib::model::{Entry, EntryType};
    use indexmap::IndexMap;

    #[test]
    fn test_highlight_terms_joins_unqualified_words_into_one_phrase() {
        assert_eq!(
            highlight_terms("variance  reduction"),
            vec![HighlightTerm {
                field: None,
                text: "variance reduction".into()
            }]
        );
    }

    #[test]
    fn test_highlight_terms_keeps_qualified_terms_separate() {
        assert_eq!(
            highlight_terms(r#"monte title:"type systems" carlo year:2020"#),
            vec![
                HighlightTerm {
                    field: None,
                    text: "monte carlo".into()
                },
                HighlightTerm {
                    field: Some("title".into()),
                    text: "type systems".into()
                },
                HighlightTerm {
                    field: Some("year".into()),
                    text: "2020".into()
                },
            ]
        );
        assert!(highlight_terms("").is_empty());
        assert!(highlight_terms("title:").is_empty());
    }

    fn make_entry(key: &str, fields: &[(&str, &str)]) -> Entry {
        let mut f = IndexMap::new();
        for (k, v) in fields {
            f.insert(k.to_string(), v.to_string());
        }
        Entry {
            entry_type: EntryType::Article,
            citation_key: key.to_string(),
            fields: f,
            group_memberships: vec![],
            raw_index: 0,
            dirty: false,
        }
    }

    #[test]
    fn test_empty_query_returns_all() {
        let e1 = make_entry("Smith2020", &[]);
        let e2 = make_entry("Doe2021", &[]);
        let entries = vec![&e1, &e2];
        let mut engine = SearchEngine::new();
        let results = engine.search(&entries, "");
        assert_eq!(results.len(), 2);
    }

    #[test]
    fn test_parse_query_no_colon() {
        assert_eq!(
            parse_query("smith"),
            vec![QueryTerm {
                field: None,
                text: "smith".into(),
                quoted: false,
                presence: None,
                literal: None,
            }]
        );
    }

    #[test]
    fn test_parse_query_with_field() {
        assert_eq!(
            parse_query("author:smith"),
            vec![QueryTerm {
                field: Some("author".into()),
                text: "smith".into(),
                quoted: false,
                presence: None,
                literal: None,
            }]
        );
    }

    #[test]
    fn test_parse_query_empty_field() {
        // colon at start — not a valid field filter
        assert_eq!(
            parse_query(":smith"),
            vec![QueryTerm {
                field: None,
                text: ":smith".into(),
                quoted: false,
                presence: None,
                literal: None,
            }]
        );
    }

    #[test]
    fn test_build_search_string_no_filter() {
        let e = make_entry("Smith2020", &[("author", "Smith, J."), ("year", "2020")]);
        let s = build_search_string(&e, None);
        assert!(s.contains("Smith2020"));
        assert!(s.contains("Smith, J."));
        assert!(s.contains("2020"));
    }

    #[test]
    fn test_build_search_string_field_filter() {
        let e = make_entry("Smith2020", &[("author", "Smith, J."), ("year", "2020")]);
        let s = build_search_string(&e, Some("author"));
        assert_eq!(s, "Smith, J.");
    }

    #[test]
    fn test_build_search_string_citekey_filter() {
        let e = make_entry("Smith2020", &[("author", "Smith, J.")]);
        let s = build_search_string(&e, Some("citation_key"));
        assert_eq!(s, "Smith2020");
    }

    #[test]
    fn test_build_search_string_type_filter() {
        let e = make_entry("Smith2020", &[]);
        let s = build_search_string(&e, Some("entrytype"));
        assert_eq!(s, "Article");
    }

    #[test]
    fn test_search_field_specific() {
        let e1 = make_entry("Smith2020", &[("author", "Smith, John")]);
        let e2 = make_entry("Doe2021", &[("author", "Doe, Jane")]);
        let entries = vec![&e1, &e2];
        let mut engine = SearchEngine::new();
        let results = engine.search(&entries, "author:Smith");
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].0, 0);
    }

    #[test]
    fn presence_terms_test_whether_a_field_has_a_value() {
        let a = make_entry("A", &[("file", ":a.pdf:PDF"), ("doi", "10.1/x")]);
        let b = make_entry("B", &[("file", " "), ("title", "has file")]);
        let c = make_entry("C", &[("file", "desc::PDF"), ("doi", "10.1/y")]);
        let entries = [&a, &b, &c];
        let mut engine = SearchEngine::new();
        for (query, expected) in [
            ("has:file", vec![0]),
            ("HAS:File", vec![0]),
            ("-missing:file", vec![0]),
            ("missing:file", vec![1, 2]),
            ("-has:file", vec![1, 2]),
            ("has:doi", vec![0, 2]),
            ("has:doi missing:file", vec![2]),
            ("missing:file title:has", vec![1]),
            ("missing:nosuchfield", vec![0, 1, 2]),
            ("missing:key", vec![]),
        ] {
            let found: Vec<usize> = engine.search(&entries, query).iter().map(|r| r.0).collect();
            assert_eq!(found, expected, "{query}");
            // The background index must agree with the direct search.
            let compiled = CompiledQuery::new(query);
            let mut buf = Vec::new();
            let indexed: Vec<usize> = (0..entries.len())
                .filter(|&i| {
                    let document = SearchDocument::new(entries[i]);
                    compiled
                        .score(&document, &mut engine.matcher, &mut buf)
                        .is_some()
                })
                .collect();
            assert_eq!(indexed, expected, "indexed {query}");
        }
        assert!(highlight_terms("has:file -has:doi").is_empty());
    }

    #[test]
    fn multi_term_queries_and_quoted_phrases() {
        let a = make_entry(
            "A",
            &[
                ("author", "Smith, John"),
                ("year", "2020"),
                ("title", "Fast neural methods"),
                ("url", "https://doi.org/10.1234/a:b"),
            ],
        );
        let b = make_entry(
            "B",
            &[
                ("author", "Smith, John"),
                ("year", "2021"),
                ("title", "Fast useful neural methods"),
            ],
        );
        let c = make_entry("C", &[("author", "Jones, Jane"), ("year", "2020")]);
        let entries = [&a, &b, &c];
        let mut engine = SearchEngine::new();
        for query in [
            "author:smith year:2020",
            "AUTHOR:smith 2020",
            "title:\"fast neural\"",
            "title:\"fast neural",
            "https://doi.org/10.1234/a:b",
            "url:https://doi.org/10.1234/a:b",
            "key:A",
            "citekey:A",
            "citation_key:A",
            "10.1234/a:b",
        ] {
            let results = engine.search(&entries, query);
            assert_eq!(
                results.iter().map(|r| r.0).collect::<Vec<_>>(),
                [0],
                "{query}"
            );
        }
        for query in [
            "nosuchfield:smith",
            "has:",
            "missing:",
            "author:",
            "author:smith year:1990",
            "\"fast methods\"",
        ] {
            assert!(engine.search(&entries, query).is_empty(), "{query}");
        }
        assert_eq!(engine.search(&entries, " \"\" ").len(), 3);
        assert_eq!(engine.search(&entries, "type:article").len(), 3);
        assert_eq!(engine.search(&entries, "smith").len(), 2);
        assert_eq!(engine.search(&entries, "smith 2020").len(), 1);
    }

    #[test]
    fn a_word_followed_by_a_colon_is_found_as_text() {
        let entry = |title: &str, extra: &[(&str, &str)]| {
            let mut fields = IndexMap::new();
            fields.insert("title".to_string(), title.to_string());
            for (name, value) in extra {
                fields.insert(name.to_string(), value.to_string());
            }
            Entry {
                entry_type: EntryType::Misc,
                citation_key: "k".into(),
                fields,
                group_memberships: vec![],
                raw_index: 0,
                dirty: false,
            }
        };
        let entries = [
            entry("MCNP: A General Code", &[]),
            entry("Fe:Cr Alloys", &[]),
            entry("Other", &[("status", "read")]),
        ];
        let entries: Vec<&Entry> = entries.iter().collect();
        let find = |query: &str| -> Vec<usize> {
            SearchEngine::new()
                .search(&entries, query)
                .into_iter()
                .map(|(i, _)| i)
                .collect()
        };
        assert_eq!(find("MCNP: A General"), [0]);
        assert_eq!(find("fe:cr"), [1]);
        assert_eq!(find("status:read"), [2]);
        assert!(find("status:unread").is_empty());
        // A field that is known stays a qualifier.
        assert!(find("author:general").is_empty());
        assert_eq!(
            highlight_terms("MCNP: A General"),
            [HighlightTerm {
                field: None,
                text: "MCNP: A General".into()
            }]
        );
    }
}
