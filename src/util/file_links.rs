//! Audits of the `file` links in a library: entries with no file, links to
//! files that do not exist, and files no entry links to. Used by the
//! `--missing-file-link` and `--broken-file-link` command-line reports and
//! the MCP `check_files` tool, so all agree with how the TUI opens files.

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use crate::bib::dedup::normalized_title_similarity;
use crate::bib::model::{Database, Entry};
use crate::util::open::{effective_file_dir, parse_file_field, resolve_file_path, ParsedFile};

/// Lowest name similarity (0 to 1) for a file to be suggested.
const SUGGESTION_THRESHOLD: f64 = 0.7;
/// Most files suggested for one broken link.
const MAX_SUGGESTIONS: usize = 3;

/// An attached file that does not exist.
#[derive(Debug, Clone)]
pub struct BrokenLink {
    pub file: ParsedFile,
    /// Where the link points.
    pub resolved: PathBuf,
}

/// The directory relative links of the library at `bib_path` resolve against:
/// JabRef's `fileDirectory` if set, otherwise the directory of `bib_path`.
pub fn file_dir(db: &Database, bib_path: &Path) -> PathBuf {
    effective_file_dir(bib_path, db.jabref_meta.file_directory.as_deref())
}

/// Whether the entry has no attached file: its `file` field is absent, blank,
/// or names no path.
pub fn has_no_file(entry: &Entry) -> bool {
    attached_files(entry).is_empty()
}

/// The entry's attached files that do not exist on disk.
pub fn broken_links(entry: &Entry, file_dir: &Path) -> Vec<BrokenLink> {
    attached_files(entry)
        .into_iter()
        .map(|file| BrokenLink {
            resolved: resolve_file_path(&file.path, file_dir),
            file,
        })
        .filter(|link| !link.resolved.exists())
        .collect()
}

/// Sorted citation keys of entries with no attached file.
pub fn missing_file_links(db: &Database) -> Vec<String> {
    sorted_keys(db, has_no_file)
}

/// Sorted citation keys of entries with at least one broken link.
pub fn broken_file_links(db: &Database, bib_path: &Path) -> Vec<String> {
    let file_dir = file_dir(db, bib_path);
    sorted_keys(db, |entry| !broken_links(entry, &file_dir).is_empty())
}

/// Files on disk that no entry links to.
#[derive(Debug, Default)]
pub struct UnlinkedFiles {
    /// Sorted paths, relative to the file directory where they are inside it
    /// (the form a link to them takes).
    pub files: Vec<String>,
    /// Directories that could not be read, with the reason.
    pub errors: Vec<String>,
}

/// Find the files no entry links to. With a JabRef `fileDirectory`, that
/// directory is searched recursively. Without one, only the directories that
/// links point into are searched, not their subdirectories: the `.bib` file
/// may sit in a home directory full of unrelated files. Hidden files, `.bib`
/// files and their backups are left out, and linked directories are not
/// followed.
pub fn unlinked_files(db: &Database, bib_path: &Path) -> UnlinkedFiles {
    let file_dir = file_dir(db, bib_path);
    let links: Vec<PathBuf> = db
        .entries
        .values()
        .flat_map(attached_files)
        .map(|f| resolve_file_path(&f.path, &file_dir))
        .collect();
    // Canonical paths, so that links differing from the name on disk only in
    // case, Unicode form or `..` components still count.
    let linked: HashSet<PathBuf> = links.iter().filter_map(|p| p.canonicalize().ok()).collect();

    let recursive = db
        .jabref_meta
        .file_directory
        .as_deref()
        .is_some_and(|d| !d.trim().is_empty());
    let mut pending: Vec<PathBuf> = if recursive {
        vec![file_dir.clone()]
    } else {
        let dirs: BTreeSet<PathBuf> = links
            .iter()
            .filter_map(|p| p.parent())
            .filter(|d| d.is_dir())
            .filter_map(|d| d.canonicalize().ok())
            .collect();
        dirs.into_iter().collect()
    };

    let root = file_dir.canonicalize().unwrap_or(file_dir);
    let mut out = UnlinkedFiles::default();
    while let Some(dir) = pending.pop() {
        let items = match std::fs::read_dir(&dir) {
            Ok(items) => items,
            Err(e) => {
                out.errors.push(format!("{}: {e}", dir.display()));
                continue;
            }
        };
        for item in items.flatten() {
            let name = item.file_name().to_string_lossy().into_owned();
            let Ok(kind) = item.file_type() else { continue };
            let lower = name.to_lowercase();
            if name.starts_with('.') || lower.ends_with(".bib") || lower.ends_with(".bib.bak") {
                continue;
            }
            if kind.is_dir() {
                if recursive {
                    pending.push(item.path());
                }
                continue;
            }
            // Dangling symlinks cannot be attached; linked directories are
            // not searched.
            let Ok(path) = item.path().canonicalize() else {
                continue;
            };
            if !path.is_file() || linked.contains(&path) {
                continue;
            }
            let shown = dir.canonicalize().unwrap_or(dir.clone()).join(&name);
            let shown = shown.strip_prefix(&root).unwrap_or(&shown);
            out.files.push(shown.to_string_lossy().into_owned());
        }
    }
    out.files.sort();
    out.errors.sort();
    out
}

/// The `candidates` (paths) whose names most resemble the linked name or the
/// citation key, best first.
pub fn suggest_files(link: &BrokenLink, citation_key: &str, candidates: &[String]) -> Vec<String> {
    let linked_stem = stem(&link.resolved.to_string_lossy());
    let key = citation_key.to_lowercase();
    let mut scored: Vec<(f64, &String)> = candidates
        .iter()
        .filter_map(|path| {
            let name = stem(path);
            [&linked_stem, &key]
                .into_iter()
                .filter_map(|want| normalized_title_similarity(want, &name, SUGGESTION_THRESHOLD))
                .max_by(f64::total_cmp)
                .map(|score| (score, path))
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(b.1)));
    scored
        .into_iter()
        .take(MAX_SUGGESTIONS)
        .map(|(_, path)| path.clone())
        .collect()
}

fn stem(path: &str) -> String {
    Path::new(path)
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase()
}

fn sorted_keys(db: &Database, matches: impl Fn(&Entry) -> bool) -> Vec<String> {
    let mut keys: Vec<String> = db
        .entries
        .values()
        .filter(|e| matches(e))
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

    #[test]
    fn test_unlinked_files_searches_file_directory_recursively() {
        let dir = tempfile::tempdir().unwrap();
        let pdf = dir.path().join("PDF");
        std::fs::create_dir_all(pdf.join("sub")).unwrap();
        for name in ["linked.pdf", "free.pdf", "sub/deep.pdf", ".hidden", "x.bib"] {
            std::fs::write(pdf.join(name), b"x").unwrap();
        }
        std::fs::write(dir.path().join("outside.pdf"), b"x").unwrap();
        let db = db("@Misc{A, file = {:sub/../linked.pdf:PDF}}\n\
             @Comment{jabref-meta: fileDirectory:PDF;}\n");
        let found = unlinked_files(&db, &dir.path().join("refs.bib"));
        let deep = Path::new("sub").join("deep.pdf");
        assert_eq!(
            found.files,
            vec!["free.pdf".to_string(), deep.to_string_lossy().into_owned()]
        );
        assert!(found.errors.is_empty());
    }

    #[test]
    fn test_unlinked_files_without_file_directory_stays_in_linked_directories() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("PDF/sub")).unwrap();
        for name in ["PDF/linked.pdf", "PDF/free.pdf", "PDF/sub/no.pdf", "no.pdf"] {
            std::fs::write(dir.path().join(name), b"x").unwrap();
        }
        let db = db("@Misc{A, file = {:PDF/linked.pdf:PDF}}\n");
        let found = unlinked_files(&db, &dir.path().join("refs.bib"));
        let free = Path::new("PDF").join("free.pdf");
        assert_eq!(found.files, vec![free.to_string_lossy().into_owned()]);
    }

    #[test]
    fn test_unlinked_files_reports_unreadable_file_directory() {
        let dir = tempfile::tempdir().unwrap();
        let db = db("@Comment{jabref-meta: fileDirectory:gone;}\n");
        let found = unlinked_files(&db, &dir.path().join("refs.bib"));
        assert!(found.files.is_empty());
        assert_eq!(found.errors.len(), 1);
    }

    #[test]
    fn test_unlinked_files_ignores_case_where_the_filesystem_does() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Paper.pdf"), b"x").unwrap();
        if !dir.path().join("paper.PDF").exists() {
            return; // case-sensitive filesystem
        }
        let db = db("@Misc{A, file = {:paper.PDF:PDF}}\n");
        let found = unlinked_files(&db, &dir.path().join("refs.bib"));
        assert!(found.files.is_empty(), "{:?}", found.files);
    }

    #[test]
    fn test_suggest_files_matches_linked_name_or_citation_key() {
        let link = BrokenLink {
            file: parse_file_field(":PhD-Thesis_Kempf.pdf:PDF").remove(0),
            resolved: PathBuf::from("/lib/PhD-Thesis_Kempf.pdf"),
        };
        let files: Vec<String> = [
            "Article_2001_Other.pdf",
            "PhD-Thesis_2011_Kempf.pdf",
            "old/phd-thesis_kempf.pdf",
            "Kempf2011Thesis.pdf",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(
            suggest_files(&link, "Kempf2011Thesis", &files),
            vec![
                "Kempf2011Thesis.pdf",
                "old/phd-thesis_kempf.pdf",
                "PhD-Thesis_2011_Kempf.pdf"
            ]
        );
    }
}
