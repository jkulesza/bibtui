//! Audits of the `file` links in a library, for the `--missing-file-link`
//! and `--broken-file-link` command-line reports.

use std::path::Path;

use crate::bib::model::{Database, Entry};
use crate::util::open::{effective_file_dir, parse_file_field, resolve_file_path, ParsedFile};

/// Sorted citation keys of entries with no attached file: the `file` field is
/// absent, blank, or names no path.
pub fn missing_file_links(db: &Database) -> Vec<String> {
    sorted_keys(db, |files| files.is_empty())
}

/// Sorted citation keys of entries with at least one attached file that does
/// not exist on disk. Relative paths are resolved as the TUI does: against
/// JabRef's `fileDirectory` if set, otherwise the directory of `bib_path`.
pub fn broken_file_links(db: &Database, bib_path: &Path) -> Vec<String> {
    let file_dir = effective_file_dir(bib_path, db.jabref_meta.file_directory.as_deref());
    sorted_keys(db, |files| {
        files
            .iter()
            .any(|f| !resolve_file_path(&f.path, &file_dir).exists())
    })
}

fn sorted_keys(db: &Database, matches: impl Fn(&[ParsedFile]) -> bool) -> Vec<String> {
    let mut keys: Vec<String> = db
        .entries
        .values()
        .filter(|e| matches(&attached_files(e)))
        .map(|e| e.citation_key.clone())
        .collect();
    keys.sort();
    keys
}

fn attached_files(entry: &Entry) -> Vec<ParsedFile> {
    entry
        .fields
        .get("file")
        .map(|v| parse_file_field(v))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bib::parser::{build_database, parse_bib_file};
    use pretty_assertions::assert_eq;

    fn db(content: &str) -> Database {
        build_database(parse_bib_file(content).unwrap())
    }

    #[test]
    fn test_missing_lists_entries_without_a_path_sorted() {
        let db = db("@Misc{Zed, title = {Z}}\n\
             @Misc{Linked, file = {:gone.pdf:PDF}}\n\
             @Misc{Blank, file = { }}\n\
             @Misc{NoPath, file = {desc::PDF}}\n\
             @Misc{Alpha, title = {A}}\n");
        assert_eq!(
            missing_file_links(&db),
            vec!["Alpha", "Blank", "NoPath", "Zed"]
        );
    }

    #[test]
    fn test_broken_lists_entries_with_any_nonexistent_file_sorted() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("ok.pdf"), b"x").unwrap();
        let db = db("@Misc{Partial, file = {:ok.pdf:PDF;:gone.pdf:PDF}}\n\
             @Misc{Good, file = {:ok.pdf:PDF}}\n\
             @Misc{Bare, file = {gone.pdf}}\n\
             @Misc{NoFile, title = {T}}\n");
        assert_eq!(
            broken_file_links(&db, &dir.path().join("refs.bib")),
            vec!["Bare", "Partial"]
        );
    }

    #[test]
    fn test_broken_resolves_against_jabref_file_directory() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("PDF")).unwrap();
        std::fs::write(dir.path().join("PDF/in_pdf.pdf"), b"x").unwrap();
        std::fs::write(dir.path().join("beside.pdf"), b"x").unwrap();
        let db = db("@Misc{InPdf, file = {:in_pdf.pdf:PDF}}\n\
             @Misc{Beside, file = {:beside.pdf:PDF}}\n\
             @Comment{jabref-meta: fileDirectory:PDF;}\n");
        assert_eq!(
            broken_file_links(&db, &dir.path().join("refs.bib")),
            vec!["Beside"]
        );
    }
}
