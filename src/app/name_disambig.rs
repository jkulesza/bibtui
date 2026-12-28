//! Name disambiguation engine: cluster similar author names across the
//! library and rewrite variants to a single canonical form.

use super::*;

impl App {
    // ── Name disambiguator ──────────────────────────────────────────────────

    /// Person-name fields that should be scanned for disambiguation.
    pub(super) const NAME_FIELDS: &'static [&'static str] = &[
        "author",
        "editor",
        "editora",
        "editorb",
        "editorc",
        "bookauthor",
        "translator",
    ];

    /// Build clusters of similar author names across all entries.
    pub(super) fn build_name_clusters(&mut self) -> Vec<NameCluster> {
        use std::collections::HashMap;

        // 1. Collect all unique person names and their usage counts.
        let mut name_counts: HashMap<String, usize> = HashMap::new();
        for entry in self.database.entries.values() {
            for &field in Self::NAME_FIELDS {
                if let Some(val) = entry.fields.get(field) {
                    for name in crate::util::author::split_name_list(val) {
                        if !name.is_empty() {
                            *name_counts.entry(name.to_string()).or_insert(0) += 1;
                        }
                    }
                }
            }
        }

        if name_counts.len() < 2 {
            return Vec::new();
        }

        // 2. Normalize each name to a canonical comparison key: lowercase last
        //    name + first-initial, so "Smith, J." and "Smith, John" compare.
        fn normalize_key(name: &str) -> String {
            let name = name.trim();
            let (last, first) = if let Some(comma) = name.find(',') {
                (name[..comma].trim(), name[comma + 1..].trim())
            } else {
                let parts: Vec<&str> = name.split_whitespace().collect();
                if parts.len() >= 2 {
                    (
                        parts[parts.len() - 1],
                        &name[..name.len() - parts[parts.len() - 1].len()],
                    )
                } else {
                    (name, "")
                }
            };
            // Strip braces for comparison
            let last_clean: String = last.chars().filter(|c| *c != '{' && *c != '}').collect();
            let first_clean: String = first
                .trim()
                .chars()
                .filter(|c| *c != '{' && *c != '}')
                .collect();
            let first_initial = first_clean.chars().next().unwrap_or(' ');
            format!(
                "{}_{}",
                last_clean.to_lowercase(),
                first_initial.to_lowercase()
            )
        }

        // 3. Group names by normalized key.
        let mut groups: HashMap<String, Vec<String>> = HashMap::new();
        for name in name_counts.keys() {
            let key = normalize_key(name);
            groups.entry(key).or_default().push(name.clone());
        }

        // 4. Also do fuzzy matching within last-name groups to catch typos.
        //    Group by lowercase last name, then use nucleo within each group.
        let mut last_name_groups: HashMap<String, Vec<String>> = HashMap::new();
        for name in name_counts.keys() {
            let name_trimmed = name.trim();
            let last = if let Some(comma) = name_trimmed.find(',') {
                name_trimmed[..comma].trim()
            } else {
                name_trimmed
                    .split_whitespace()
                    .next_back()
                    .unwrap_or(name_trimmed)
            };
            let last_clean: String = last.chars().filter(|c| *c != '{' && *c != '}').collect();
            last_name_groups
                .entry(last_clean.to_lowercase())
                .or_default()
                .push(name.clone());
        }

        // Use nucleo fuzzy matching to find similar names within the same
        // last-name bucket.
        use nucleo_matcher::pattern::{AtomKind, CaseMatching, Normalization, Pattern};
        use nucleo_matcher::{Config as NucleoConfig, Matcher, Utf32Str};

        let mut matcher = Matcher::new(NucleoConfig::DEFAULT);

        // Which group each merged group went into, so that a chain of merges
        // ends in one group whatever order the pairs are visited in.
        let mut merged_into: HashMap<String, String> = HashMap::new();
        fn root(merged_into: &HashMap<String, String>, mut key: String) -> String {
            while let Some(next) = merged_into.get(&key) {
                key = next.clone();
            }
            key
        }

        // For each last-name bucket with >1 name, check pairwise fuzzy scores
        for bucket_names in last_name_groups.values() {
            for (i, a) in bucket_names.iter().enumerate() {
                for b in &bucket_names[i + 1..] {
                    let key_a = root(&merged_into, normalize_key(a));
                    let key_b = root(&merged_into, normalize_key(b));
                    if key_a == key_b {
                        continue; // already grouped
                    }
                    // The score depends on which name is the pattern.
                    let mut similar = |pattern: &str, text: &str| {
                        let pattern = Pattern::new(
                            pattern,
                            CaseMatching::Ignore,
                            Normalization::Smart,
                            AtomKind::Fuzzy,
                        );
                        let mut buf = Vec::new();
                        pattern
                            .score(Utf32Str::new(text, &mut buf), &mut matcher)
                            .is_some_and(|score| score > 80)
                    };
                    if similar(a, b) || similar(b, a) {
                        if let Some(names) = groups.remove(&key_b) {
                            groups.entry(key_a.clone()).or_default().extend(names);
                        }
                        merged_into.insert(key_b, key_a);
                    }
                }
            }
        }

        // 5. Remove empty groups and groups with only one unique name.
        let mut clusters: Vec<NameCluster> = Vec::new();
        for unique in groups.values().flat_map(|names| split_by_person(names)) {
            if unique.len() < 2 {
                continue;
            }
            let mut variants: Vec<NameVariant> = unique
                .iter()
                .map(|n| NameVariant {
                    name: n.clone(),
                    count: *name_counts.get(n).unwrap_or(&0),
                })
                .collect();
            variants.sort_by(|a, b| b.count.cmp(&a.count).then(a.name.cmp(&b.name)));
            let canonical_idx = variants
                .iter()
                .enumerate()
                .max_by_key(|(_, v)| v.name.len())
                .map(|(i, _)| i)
                .unwrap_or(0);
            let canonical = variants[canonical_idx].name.clone();
            clusters.push(NameCluster {
                canonical,
                variants,
                selected_variant: canonical_idx,
            });
        }
        clusters.sort_by_key(|a| a.canonical.to_lowercase());
        clusters
    }

    /// Apply name disambiguation: replace all variant names with the selected
    /// canonical form in each cluster.
    pub(super) fn apply_name_disambiguation(&mut self) {
        let state = match self.name_disambig_state.take() {
            Some(s) => s,
            None => return,
        };
        if state.clusters.is_empty() {
            self.mode = InputMode::Normal;
            return;
        }

        let mut replacements: std::collections::HashMap<String, String> =
            std::collections::HashMap::new();
        for cluster in &state.clusters {
            for variant in &cluster.variants {
                if variant.name != cluster.canonical {
                    replacements.insert(variant.name.clone(), cluster.canonical.clone());
                }
            }
        }

        if replacements.is_empty() {
            self.mode = InputMode::Normal;
            self.status_message = Some("No changes needed".to_string());
            return;
        }

        // Collect all mutations first (entry_key, field, old_val, new_val).
        let mut mutations: Vec<(String, String, String, String)> = Vec::new();
        for (key, entry) in &self.database.entries {
            for &field in Self::NAME_FIELDS {
                let val = match entry.fields.get(field) {
                    Some(v) => v,
                    None => continue,
                };
                let names = crate::util::author::split_name_list(val);
                let mut changed = false;
                let new_names: Vec<String> = names
                    .iter()
                    .map(|n| {
                        let trimmed = n.trim();
                        if let Some(canonical) = replacements.get(trimmed) {
                            changed = true;
                            canonical.clone()
                        } else {
                            trimmed.to_string()
                        }
                    })
                    .collect();
                if changed {
                    mutations.push((
                        key.clone(),
                        field.to_string(),
                        val.clone(),
                        new_names.join(" and "),
                    ));
                }
            }
        }

        let changed_count = mutations.len();
        let mut undo_items: Vec<UndoItem> = Vec::with_capacity(changed_count);
        for (key, field, old_val, new_val) in mutations {
            undo_items.push(UndoItem::FieldChanged {
                entry_key: key.clone(),
                field_name: field.clone(),
                old_value: Some(old_val),
            });
            if let Some(entry) = self.database.entries.get_mut(&key) {
                entry.fields.insert(field, new_val);
                entry.dirty = true;
            }
        }
        if !undo_items.is_empty() {
            // One batch so a single undo reverts the whole disambiguation.
            self.push_undo(UndoItem::Batch(undo_items));
        }

        self.mode = InputMode::Normal;
        self.status_message = Some(format!(
            "Disambiguated: {} field{} updated",
            changed_count,
            if changed_count == 1 { "" } else { "s" },
        ));
    }
}

/// Split names with the same surname into sets that can each be one person.
/// `Smith, John` and `Smith, Jane` never share a set, and `Smith, J.`, which
/// could be either, is left out when both occur.
fn split_by_person(names: &[String]) -> Vec<Vec<String>> {
    let mut names: Vec<(Vec<String>, String)> =
        names.iter().map(|n| (given_words(n), n.clone())).collect();
    // Fullest names first: the shorter forms then join the one they fit.
    names.sort_by(|(a, name_a), (b, name_b)| {
        let length = |words: &[String]| words.iter().map(|w| w.chars().count()).sum::<usize>();
        length(b).cmp(&length(a)).then_with(|| name_a.cmp(name_b))
    });
    names.dedup();
    let mut people: Vec<Vec<(Vec<String>, String)>> = Vec::new();
    for (words, name) in names {
        let mut fitting = people.iter_mut().filter(|person| {
            person.first().is_some_and(|(full, _)| {
                same_given_names(full, &words, false)
                    && person
                        .iter()
                        .all(|(other, _)| same_given_names(other, &words, true))
            })
        });
        match (fitting.next(), fitting.next()) {
            (Some(person), None) => person.push((words, name)),
            (Some(_), Some(_)) => {} // could be either person
            (None, _) => people.push(vec![(words, name)]),
        }
    }
    people
        .into_iter()
        .map(|person| person.into_iter().map(|(_, name)| name).collect())
        .collect()
}

/// The words of a name's given part in lowercase, without accents or markup.
fn given_words(name: &str) -> Vec<String> {
    let given = crate::util::author::split_person(name).given;
    crate::bib::dedup::normalize_title(&given)
        .split(' ')
        .filter(|w| !w.is_empty())
        .map(|w| w.chars().map(nucleo_matcher::chars::normalize).collect())
        .collect()
}

/// Whether two lists of given names can belong to one person, comparing them
/// word by word as far as both go. An initial fits any word starting with it;
/// with `ignore_initials` it fits every word.
fn same_given_names(a: &[String], b: &[String], ignore_initials: bool) -> bool {
    a.iter().zip(b).all(|(a, b)| {
        let (long, short) = if a.chars().count() >= b.chars().count() {
            (a, b)
        } else {
            (b, a)
        };
        let (l, s) = (long.chars().count(), short.chars().count());
        if s == 1 && l > 1 && ignore_initials {
            return true;
        }
        // Dan / Daniel, but not Jan / Jane.
        let shortened = long.starts_with(short.as_str()) && (s == 1 || l == s || l >= s + 2);
        // Slips such as `onathan`. Short names are too often one letter apart.
        let misspelled = s >= 5 && {
            let chars = |w: &str| w.chars().collect::<Vec<char>>();
            long.contains(short.as_str())
                || crate::bib::dedup::bounded_levenshtein(&chars(long), &chars(short), 1).is_some()
        };
        shortened || misspelled
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(names: &[&str]) -> Vec<Vec<String>> {
        let names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
        split_by_person(&names)
    }

    #[test]
    fn different_given_names_are_different_people() {
        for (a, b) in [
            ("Smith, John", "Smith, Jane A."),
            ("Smith, J. A.", "Smith, J. B."),
            ("Smith, Jan", "Smith, Jane"),
        ] {
            assert_eq!(split(&[a, b]).len(), 2, "{a} / {b}");
        }
    }

    #[test]
    fn forms_of_one_name_stay_together() {
        for (a, b) in [
            ("Smith, John A.", "J. Smith"),
            ("Smith, John", "Smith, J. A."),
            ("Smith, Jos{\\'e}", "Smith, Jose"),
            ("Smith, Jonathan", "Smith, onathan"),
            ("Smith, Dan", "Smith, Daniel"),
        ] {
            assert_eq!(split(&[a, b]).len(), 1, "{a} / {b}");
        }
    }

    #[test]
    fn an_initial_that_fits_two_people_is_left_out() {
        assert_eq!(
            split(&["Smith, J.", "Smith, John", "Smith, Jane", "Smith, Jane B."]),
            [vec!["Smith, Jane B.", "Smith, Jane"], vec!["Smith, John"]]
        );
    }
}
