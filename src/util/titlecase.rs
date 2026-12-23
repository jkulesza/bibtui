/// Convert `input` to English title case.
///
/// - Words that case-insensitively match an entry in `ignore_words` are reproduced
///   in the canonical form given in that list (e.g. "mcnp" → "MCNP"), also with
///   punctuation around them ("(mcnp):" → "(MCNP):").
/// - Text in braces (BibTeX case protection), math (`$...$`) and LaTeX command
///   names are never changed. A special character such as `{\"O}` is a letter of
///   its word, as in BibTeX.
/// - Words in `stop_words` are lowercased unless they are the first or last word.
/// - Hyphenated compounds are split on `-`; each part is titlecased independently
///   (after the first part, stop words remain lowercase but other words are
///   capitalized, matching standard hyphenated-title-case rules).
/// - All other words are capitalized (first letter upper, rest lower).
pub fn apply_titlecase(input: &str, ignore_words: &[String], stop_words: &[String]) -> String {
    // A value enclosed in a single balanced brace pair (e.g. a field created by
    // pasting into an empty editor, which pre-fills protective braces) is
    // unwrapped, titlecased, and re-wrapped — otherwise the outer braces would
    // shield the first and last words from titlecasing.
    if let Some(inner) = strip_outer_braces(input) {
        return format!("{{{}}}", apply_titlecase(inner, ignore_words, stop_words));
    }
    let chars = classify(input);
    let words: Vec<&[TitleChar]> = chars
        .split(|t| t.c.is_whitespace())
        .filter(|w| !w.is_empty())
        .collect();
    let n = words.len();
    words
        .iter()
        .enumerate()
        .map(|(i, word)| {
            let is_boundary = i == 0 || i == n - 1;
            titlecase_compound_word(word, is_boundary, ignore_words, stop_words)
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A character of a title and how its surroundings constrain it.
#[derive(Clone, Copy)]
struct TitleChar {
    c: char,
    /// Its case must not change.
    protected: bool,
    /// Inside a brace group or formula, so not at the start of a word.
    nested: bool,
}

/// Mark the parts of a title whose case is not ours to change. A brace or
/// dollar sign without a partner protects nothing.
fn classify(input: &str) -> Vec<TitleChar> {
    let c: Vec<char> = input.chars().collect();
    let n = c.len();
    let mut out: Vec<TitleChar> = c
        .iter()
        .map(|&c| TitleChar {
            c,
            protected: false,
            nested: false,
        })
        .collect();
    let mut closing = vec![None; n];
    let mut open = Vec::new();
    let mut i = 0;
    while i < n {
        match c[i] {
            '\\' => i += 1,
            '{' => open.push(i),
            '}' => {
                if let Some(start) = open.pop() {
                    closing[start] = Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }

    // End of the enclosing special character; groups up to there are its
    // arguments rather than protection.
    let mut special_end = 0;
    let mut i = 0;
    while i < n {
        let mut end = i; // last index of a protected run starting at `i`
        match c[i] {
            '\\' => {
                let mut j = i + 1;
                while j < n && c[j].is_ascii_alphabetic() {
                    j += 1;
                }
                let name: String = c[i + 1..j].iter().collect();
                // Commands that are themselves letters, e.g. `\O`, change case
                // like letters (a word starting with one is left alone).
                let is_letter = matches!(name.as_str(), "O" | "L" | "AE" | "OE" | "AA");
                if name.is_empty() {
                    end = (i + 1).min(n - 1);
                    // `\"{O}`: the group is the accent's argument.
                    let is_accent = matches!(c[end], '"' | '\'' | '^' | '`' | '~' | '=' | '.');
                    if let Some(close) = closing.get(end + 1).copied().flatten() {
                        if is_accent {
                            special_end = special_end.max(close);
                        }
                    }
                } else if is_letter && i > 0 && c[i - 1] == '{' {
                    i = j;
                    continue;
                } else {
                    end = j - 1;
                }
                for t in &mut out[i..=end] {
                    t.protected = true;
                }
            }
            '$' => {
                let display = c.get(i + 1) == Some(&'$');
                let mut j = i + if display { 2 } else { 1 };
                while j < n && c[j] != '$' {
                    j += if c[j] == '\\' { 2 } else { 1 };
                }
                if j < n {
                    end = if display { (j + 1).min(n - 1) } else { j };
                    for t in &mut out[i..=end] {
                        t.protected = true;
                    }
                    for t in &mut out[i + 1..=end] {
                        t.nested = true;
                    }
                }
            }
            '{' => {
                if let Some(close) = closing[i] {
                    for t in &mut out[i + 1..=close] {
                        t.nested = true;
                    }
                    if c[i + 1] == '\\' {
                        special_end = special_end.max(close);
                    } else if i >= special_end {
                        end = close;
                        for t in &mut out[i..=close] {
                            t.protected = true;
                        }
                    }
                }
            }
            _ => {}
        }
        i = end + 1;
    }
    out
}

/// Return the contents of `s` when the whole string is enclosed in a single
/// balanced pair of braces (`{...}`); `None` otherwise. `{Monte Carlo} codes`
/// is not enclosed — its opening brace closes before the end of the string.
fn strip_outer_braces(s: &str) -> Option<&str> {
    let inner = s.strip_prefix('{')?.strip_suffix('}')?;
    let mut depth = 1usize; // depth inside the outer brace
    for c in inner.chars() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth = depth.checked_sub(1)?; // None: unbalanced
                if depth == 0 {
                    return None; // outer brace closes before the end
                }
            }
            _ => {}
        }
    }
    // depth must return to exactly the outer level for the pair to be balanced
    if depth == 1 {
        Some(inner)
    } else {
        None
    }
}

fn text(chars: &[TitleChar]) -> String {
    chars.iter().map(|t| t.c).collect()
}

/// The canonical form of `chars` when it is an ignored word.
fn ignored_word<'a>(chars: &[TitleChar], ignore_words: &'a [String]) -> Option<&'a String> {
    if chars.iter().any(|t| t.protected) {
        return None;
    }
    let lower = text(chars).to_lowercase();
    ignore_words.iter().find(|iw| iw.to_lowercase() == lower)
}

/// Handle a single space-separated token, which may be a hyphenated compound.
fn titlecase_compound_word(
    word: &[TitleChar],
    force_cap: bool,
    ignore_words: &[String],
    stop_words: &[String],
) -> String {
    // The rest of a brace group or formula that contains a space.
    if word[0].nested {
        return text(word);
    }
    if let Some(canonical) = ignored_word(word, ignore_words) {
        return canonical.clone();
    }
    word.split(|t| t.c == '-' && !t.nested)
        .enumerate()
        .map(|(j, part)| {
            // First part inherits the boundary status of the whole compound.
            // Parts after a hyphen are treated as non-boundary: stop words stay
            // lowercase, all other words are capitalized.
            titlecase_word(part, j == 0 && force_cap, ignore_words, stop_words)
        })
        .collect::<Vec<_>>()
        .join("-")
}

fn titlecase_word(
    word: &[TitleChar],
    force_cap: bool,
    ignore_words: &[String],
    stop_words: &[String],
) -> String {
    // Punctuation such as an opening parenthesis is not part of the word.
    let is_word_char = |t: &TitleChar| t.c.is_alphanumeric() || t.protected || t.c == '{';
    let Some(start) = word.iter().position(is_word_char) else {
        return text(word);
    };
    // Pass through words that begin with protected text unchanged.
    if word[start].c == '{' || (word[start].protected && word[start].c != '\\') {
        return text(word);
    }
    let end = word.iter().rposition(is_word_char).unwrap_or(start) + 1;
    let (before, rest) = word.split_at(start);
    let (core, after) = rest.split_at(end - start);

    // Check ignore list — case-insensitive lookup, return canonical form.
    if let Some(canonical) = ignored_word(rest, ignore_words) {
        return text(before) + canonical;
    }
    if let Some(canonical) = ignored_word(core, ignore_words) {
        return text(before) + canonical + &text(after);
    }

    // Lowercase stop words (unless at a boundary).
    let lower = text(rest).to_lowercase();
    if !force_cap && stop_words.iter().any(|sw| sw.to_lowercase() == lower) {
        return text(before) + &lower;
    }

    // Capitalize: first letter upper, remainder lower. After a command that
    // is not an accent (`\LaTeX`) there is no first letter to capitalize.
    let mut out = text(before);
    let mut first = true;
    for t in rest {
        if t.protected {
            out.push(t.c);
            first &= !t.c.is_alphabetic();
        } else if first && t.c.is_alphanumeric() {
            out.extend(t.c.to_uppercase());
            first = false;
        } else {
            out.extend(t.c.to_lowercase());
        }
    }
    out
}

/// Strip BibTeX case-protecting inner braces from a string for display purposes.
///
/// Removes all `{` and `}` characters. The stored field value is never modified;
/// this is a display-only transformation.
///
/// Example: `"{Monte Carlo} transport in {OpenMC}"` → `"Monte Carlo transport in OpenMC"`
pub fn strip_case_braces(s: &str) -> String {
    s.chars().filter(|&c| c != '{' && c != '}').collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ignore() -> Vec<String> {
        vec!["MCNP".to_string(), "OpenMC".to_string()]
    }

    fn stops() -> Vec<String> {
        crate::config::schema::TitlecaseConfig::default().stop_words
    }

    #[test]
    fn test_basic_titlecase() {
        assert_eq!(
            apply_titlecase("transport of neutrons in a reactor", &ignore(), &stops()),
            "Transport of Neutrons in a Reactor"
        );
    }

    #[test]
    fn test_ignore_words() {
        assert_eq!(
            apply_titlecase("using mcnp and openmc for simulation", &ignore(), &stops()),
            "Using MCNP and OpenMC for Simulation"
        );
    }

    #[test]
    fn test_brace_passthrough() {
        assert_eq!(
            apply_titlecase("transport in {Monte Carlo} codes", &ignore(), &stops()),
            "Transport in {Monte Carlo} Codes"
        );
    }

    #[test]
    fn test_strip_case_braces() {
        assert_eq!(
            strip_case_braces("{Monte Carlo} transport in {OpenMC}"),
            "Monte Carlo transport in OpenMC"
        );
    }

    #[test]
    fn test_hyphenated_compound_capitalizes_parts() {
        // Non-stop-word parts after a hyphen should be capitalized.
        assert_eq!(
            apply_titlecase("two-dimensional neutron transport", &[], &stops()),
            "Two-Dimensional Neutron Transport"
        );
    }

    #[test]
    fn test_hyphenated_stop_word_stays_lower() {
        // Stop words after a hyphen remain lowercase.
        assert_eq!(
            apply_titlecase("state-of-the-art reactor design", &[], &stops()),
            "State-of-the-Art Reactor Design"
        );
    }

    #[test]
    fn test_hyphenated_at_end_of_title() {
        // Last space-separated word: force_cap=true for the whole compound.
        // The first part of the hyphen gets force_cap=true; subsequent parts get false.
        assert_eq!(
            apply_titlecase("reactor design high-fidelity", &[], &stops()),
            "Reactor Design High-Fidelity"
        );
    }

    #[test]
    fn test_fully_wrapped_value_titlecased_inside_braces() {
        // Pasting into an empty field wraps the whole value in protective
        // braces; titlecase must still reach the first and last words.
        assert_eq!(
            apply_titlecase(
                "{Discrimination between gamma and mixed gamma-neutron fields by X-ray diffraction changes in alanine}",
                &[],
                &stops()
            ),
            "{Discrimination Between Gamma and Mixed Gamma-Neutron Fields by X-Ray Diffraction Changes in Alanine}"
        );
    }

    #[test]
    fn test_wrapped_value_preserves_inner_protected_groups() {
        assert_eq!(
            apply_titlecase("{transport in {Monte Carlo} codes}", &ignore(), &stops()),
            "{Transport in {Monte Carlo} Codes}"
        );
    }

    #[test]
    fn test_double_wrapped_value_unwraps_recursively() {
        assert_eq!(
            apply_titlecase("{{neutron transport}}", &[], &stops()),
            "{{Neutron Transport}}"
        );
    }

    #[test]
    fn test_adjacent_brace_groups_are_not_treated_as_wrapped() {
        // Starts with { and ends with } but the outer brace closes early —
        // these are two separate protection groups, both passed through.
        assert_eq!(
            apply_titlecase("{MCNP} and {OpenMC}", &[], &stops()),
            "{MCNP} and {OpenMC}"
        );
    }

    #[test]
    fn test_unbalanced_braces_fall_back_to_word_rules() {
        assert_eq!(
            apply_titlecase("{unclosed brace title", &[], &stops()),
            "{unclosed Brace Title"
        );
    }
}
