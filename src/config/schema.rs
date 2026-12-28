use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub general: GeneralConfig,
    pub import: ImportConfig,
    pub display: DisplayConfig,
    pub citation: CitationConfig,
    pub citekey: CitekeyConfig,
    pub entry_types: IndexMap<String, EntryTypeConfig>,
    pub save: SaveConfig,
    pub theme: ThemeConfig,
    pub titlecase: TitlecaseConfig,
    pub field_groups: Vec<CustomFieldGroup>,
    pub duplicates: DuplicatesConfig,
    /// Per-mode user-defined keybinding overrides.
    ///
    /// Keys are mode names (`normal`, `detail`, `search`, `editing`,
    /// `settings`, `citation_preview`). Values are maps of key-spec strings
    /// (e.g. `"ctrl-n"`, `"o"`, `"shift-g"`) to action names (e.g.
    /// `"AddEntry"`, `"OpenDetail"`).
    ///
    /// User bindings are checked before built-in defaults.  To effectively
    /// unbind a key, map it to `"None"`.
    pub keybindings: IndexMap<String, IndexMap<String, String>>,
}

impl Default for Config {
    fn default() -> Self {
        super::defaults::default_config()
    }
}

impl Config {
    /// Collect warnings for unrecognized enumerated config values instead of
    /// letting them silently fall back to default behavior. Returned strings
    /// are surfaced in the startup status message.
    pub fn validation_warnings(&self) -> Vec<String> {
        let mut warnings = Vec::new();

        const FIELD_ORDERS: &[&str] = &["jabref", "alphabetical"];
        if !FIELD_ORDERS.contains(&self.save.field_order.as_str()) {
            warnings.push(format!(
                "unrecognized save.field_order '{}' (expected 'jabref' or 'alphabetical'); using 'jabref'",
                self.save.field_order
            ));
        }

        const ENTRY_SORT_ORDERS: &[&str] = &["citation_key", "none"];
        if !ENTRY_SORT_ORDERS.contains(&self.save.entry_sort_order.as_str()) {
            warnings.push(format!(
                "unrecognized save.entry_sort_order '{}' (expected 'citation_key' or 'none'); using 'citation_key'",
                self.save.entry_sort_order
            ));
        }

        let threshold = self.duplicates.title_threshold;
        if !(0.0..=1.0).contains(&threshold) {
            warnings.push(format!(
                "duplicates.title_threshold {} is outside 0.0–1.0; clamped",
                threshold
            ));
        }

        warnings.extend(self.theme.invalid_color_warnings());

        warnings
    }
}

/// Duplicate-entry detection (`U` / `:dups`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DuplicatesConfig {
    /// Minimum normalized title similarity (0.0–1.0) for two entries without
    /// a shared identifier to count as possible duplicates.
    pub title_threshold: f64,
    /// A title match also requires the same year (when both have one).
    pub require_same_year: bool,
    /// A title match also requires the same first-author surname.
    pub require_same_author: bool,
    /// Report possible duplicates in the status bar when a file is opened.
    pub check_on_load: bool,
    /// Offer to merge when an imported or newly added entry matches one
    /// already in the library.
    pub check_on_import: bool,
}

impl Default for DuplicatesConfig {
    fn default() -> Self {
        DuplicatesConfig {
            title_threshold: 0.9,
            require_same_year: true,
            require_same_author: true,
            check_on_load: true,
            check_on_import: true,
        }
    }
}

impl DuplicatesConfig {
    pub fn settings(&self) -> crate::bib::dedup::DedupSettings {
        crate::bib::dedup::DedupSettings {
            title_threshold: self.title_threshold,
            require_same_year: self.require_same_year,
            require_same_author: self.require_same_author,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ImportConfig {
    /// Maximum PDF download size in MiB. Existing files are never overwritten.
    pub max_pdf_size_mb: u64,
    /// Address sent to Unpaywall, which refuses requests without a real one,
    /// when looking for open-access PDFs. Empty: Unpaywall is not asked.
    pub unpaywall_email: String,
}

impl Default for ImportConfig {
    fn default() -> Self {
        Self {
            max_pdf_size_mb: 100,
            unpaywall_email: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralConfig {
    pub bib_file: Option<String>,
    pub editor: String,
    pub backup_on_save: bool,
    /// What `yy` copies to the clipboard.
    ///
    /// Values: `citation_key` | `bibtex` | `formatted` | `file` | `prompt`
    ///
    /// `file` copies the attached file(s) themselves, for pasting as
    /// attachments. `prompt` opens a picker dialog each time so the user can
    /// choose; the picker lists the most-used choices first.
    pub yank_format: String,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        GeneralConfig {
            bib_file: None,
            editor: "nvim".to_string(),
            backup_on_save: true,
            yank_format: "prompt".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DisplayConfig {
    pub show_groups: bool,
    pub group_sidebar_width: u16,
    pub columns: Vec<ColumnConfig>,
    pub default_sort: SortConfig,
    /// Show BibTeX case-protecting braces (e.g. `{MCNP}`) in field values.
    /// Toggle at runtime with `B`. Default false (braces hidden).
    pub show_braces: bool,
    /// Render LaTeX markup (accents, math, dashes) to Unicode for display.
    /// Toggle at runtime with `L`. Default true.
    pub render_latex: bool,
    /// Abbreviate author lists in the entry list (1 author → last name;
    /// 2 → "Last1 and Last2"; 3+ → "Last1 et al."). Default true.
    pub abbreviate_authors: bool,
}

impl Default for DisplayConfig {
    fn default() -> Self {
        DisplayConfig {
            show_groups: true,
            group_sidebar_width: 30,
            columns: super::defaults::default_columns(),
            default_sort: SortConfig {
                field: "citation_key".to_string(),
                ascending: true,
            },
            show_braces: false,
            render_latex: true,
            abbreviate_authors: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColumnConfig {
    pub field: String,
    pub header: String,
    pub width: ColumnWidth,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_width: Option<u16>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ColumnWidth {
    Fixed(u16),
    Percent(u16),
    Flex,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SortConfig {
    pub field: String,
    pub ascending: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CitekeyConfig {
    pub templates: IndexMap<String, String>,
}

impl Default for CitekeyConfig {
    fn default() -> Self {
        CitekeyConfig {
            templates: super::defaults::default_citekey_templates(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EntryTypeConfig {
    pub required: Vec<String>,
    pub optional: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SaveConfig {
    pub align_fields: bool,
    /// Field ordering strategy on save.
    /// `"jabref"` (default) — preserve JabRef/original field order;
    /// `"alphabetical"` — sort fields within required / optional / nonstandard groups.
    pub field_order: String,
    /// Rename attached files to match the citation key on save.
    /// Single file: `citekey.ext`. Multiple files: `citekey_1.ext`, `citekey_2.ext`, …
    pub sync_filenames: bool,
    // ── Save actions (applied to all entries on save) ────────────────────────
    /// Strip leading/trailing whitespace from every field value
    /// (`{University of Texas }` → `{University of Texas}`).
    pub save_action_trim_whitespace: bool,
    /// Escape bare `_` as `\_` in text fields (skips math mode).
    pub save_action_escape_underscores: bool,
    /// Escape bare `&` as `\&` in text fields.
    pub save_action_escape_ampersands: bool,
    /// Trim a single trailing slash from `url` fields (the path root slash is
    /// kept). Percent-encoded characters (e.g. `%20`) are preserved as-is.
    pub save_action_cleanup_url: bool,
    /// Escape bare `%` as `\%` and collapse multiple spaces in text fields.
    pub save_action_latex_cleanup: bool,
    /// Normalise the `date` field to ISO 8601 (`yyyy-MM-dd` / `yyyy-MM`).
    pub save_action_normalize_date: bool,
    /// Normalise the `month` field to a three-letter BibTeX abbreviation.
    pub save_action_normalize_month: bool,
    /// Normalise person names to "Last, First" form in `author` / `editor` fields.
    pub save_action_normalize_names_of_persons: bool,
    /// Normalise page ranges to double-hyphen format (`1-5` → `1--5`).
    pub save_action_normalize_page_numbers: bool,
    /// Strip hyphens/spaces from ISBN fields and uppercase the check digit.
    pub save_action_normalize_isbn: bool,
    /// Convert ordinal suffixes to LaTeX superscripts (`1st` → `1\textsuperscript{st}`).
    pub save_action_ordinals_to_superscript: bool,
    /// Convert Unicode characters to their LaTeX equivalents (`é` → `{\'e}`).
    pub save_action_unicode_to_latex: bool,
    /// Create/sync `journal_abbrev` (ISO 4) and `journal_full` companion fields,
    /// and rewrite `journal` per `journal_field_content`. Default: false.
    pub save_action_abbreviate_journal: bool,
    /// Regenerate all citation keys from their configured templates on save.
    /// Default: true.
    pub save_action_regenerate_citekeys: bool,
    /// Controls what the `journal` field holds after the abbreviation save action.
    /// `"full"` (default) — journal field holds the full name; `"abbreviated"` — journal field holds the ISO 4 abbrev.
    pub journal_field_content: String,
    /// User-supplied full-name → abbreviation overrides (case-insensitive).
    pub journal_abbreviations: IndexMap<String, String>,
    /// Sort order for entries in the written file.
    /// `"citation_key"` (default) — alphabetical by citation key (case-insensitive);
    /// `"none"` — preserve original file order.
    pub entry_sort_order: String,
}

impl Default for SaveConfig {
    fn default() -> Self {
        SaveConfig {
            align_fields: true,
            field_order: "jabref".to_string(),
            sync_filenames: false,
            save_action_trim_whitespace: true,
            save_action_escape_underscores: true,
            save_action_escape_ampersands: true,
            save_action_cleanup_url: true,
            save_action_latex_cleanup: true,
            save_action_normalize_date: true,
            save_action_normalize_month: true,
            save_action_normalize_names_of_persons: true,
            save_action_normalize_page_numbers: true,
            save_action_normalize_isbn: true,
            save_action_ordinals_to_superscript: true,
            save_action_unicode_to_latex: true,
            save_action_abbreviate_journal: false,
            save_action_regenerate_citekeys: true,
            journal_field_content: "full".to_string(),
            journal_abbreviations: IndexMap::new(),
            entry_sort_order: "citation_key".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TitlecaseConfig {
    /// Words to reproduce verbatim regardless of position (case-insensitive match).
    /// Defaults to ["MCNP", "OpenMC"].
    pub ignore_words: Vec<String>,
    /// Words lowercased in title case unless they are the first or last word.
    /// Defaults to standard English articles, conjunctions, and short prepositions.
    pub stop_words: Vec<String>,
}

impl Default for TitlecaseConfig {
    fn default() -> Self {
        TitlecaseConfig {
            ignore_words: vec!["MCNP".to_string(), "OpenMC".to_string()],
            stop_words: vec![
                "a", "an", "and", "as", "at", "but", "by", "for", "in", "nor", "of", "off", "on",
                "or", "out", "per", "so", "the", "to", "up", "via", "vs", "yet",
            ]
            .into_iter()
            .map(str::to_string)
            .collect(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeConfig {
    pub selected_bg: String,
    pub selected_fg: String,
    pub header_bg: String,
    pub header_fg: String,
    pub search_match: String,
    pub border_color: String,
}

impl Default for ThemeConfig {
    fn default() -> Self {
        ThemeConfig {
            selected_bg: "#3b4261".to_string(),
            selected_fg: "#c0caf5".to_string(),
            header_bg: "#1a1b26".to_string(),
            header_fg: "#7aa2f7".to_string(),
            search_match: "#ff9e64".to_string(),
            border_color: "#565f89".to_string(),
        }
    }
}

impl ThemeConfig {
    /// `(name, value)` for every color slot, in settings order.
    pub fn colors(&self) -> [(&'static str, &str); 6] {
        [
            ("selected_bg", &self.selected_bg),
            ("selected_fg", &self.selected_fg),
            ("header_bg", &self.header_bg),
            ("header_fg", &self.header_fg),
            ("search_match", &self.search_match),
            ("border_color", &self.border_color),
        ]
    }

    /// One warning per color that is not a `#rrggbb` hex string.
    pub fn invalid_color_warnings(&self) -> Vec<String> {
        self.colors()
            .iter()
            .filter(|(_, value)| parse_hex_color(value).is_none())
            .map(|(name, value)| {
                format!("theme.{name} '{value}' is not a #rrggbb color; using the default")
            })
            .collect()
    }
}

/// Parse a `#rrggbb` color (case-insensitive). Anything else, including
/// non-ASCII input of the right byte length, is rejected.
pub fn parse_hex_color(hex: &str) -> Option<(u8, u8, u8)> {
    let digits = hex.strip_prefix('#')?.as_bytes();
    if digits.len() != 6 || !digits.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    let channel = |i: usize| {
        let pair = std::str::from_utf8(&digits[i..i + 2]).ok()?;
        u8::from_str_radix(pair, 16).ok()
    };
    Some((channel(0)?, channel(2)?, channel(4)?))
}

/// Configuration for the citation preview popup (Space in entry list).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CitationConfig {
    /// Bibliography style used to format the preview and formatted yank.
    /// Supported: IEEEtranN (default), slidefooter.
    pub style: String,
}

impl Default for CitationConfig {
    fn default() -> Self {
        CitationConfig {
            style: "IEEEtranN".to_string(),
        }
    }
}

/// A named group of extra fields shown as a separate section in the detail view.
/// Fields listed here that are present on an entry are pulled out of the generic
/// "Other" section and shown under their own header.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomFieldGroup {
    pub name: String,
    pub fields: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_field_order_is_jabref() {
        assert_eq!(Config::default().save.field_order, "jabref");
    }

    #[test]
    fn test_validation_warnings_flag_invalid_theme_colors() {
        let mut cfg = Config::default();
        cfg.theme.selected_bg = "#aéabc".into();
        cfg.theme.header_fg = "#12345".into();
        let warnings = cfg.validation_warnings();
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert!(warnings[0].contains("theme.selected_bg"));
        assert!(warnings[1].contains("theme.header_fg"));
    }

    #[test]
    fn test_validation_warnings_empty_for_default_config() {
        assert!(Config::default().validation_warnings().is_empty());
    }

    #[test]
    fn test_validation_warns_on_unrecognized_field_order() {
        let mut cfg = Config::default();
        cfg.save.field_order = "alpha".to_string();
        let warnings = cfg.validation_warnings();
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("field_order"), "got: {}", warnings[0]);
        assert!(warnings[0].contains("alpha"), "got: {}", warnings[0]);
    }

    #[test]
    fn test_validation_warns_on_unrecognized_entry_sort_order() {
        let mut cfg = Config::default();
        cfg.save.entry_sort_order = "author".to_string();
        let warnings = cfg.validation_warnings();
        assert_eq!(warnings.len(), 1);
        assert!(
            warnings[0].contains("entry_sort_order"),
            "got: {}",
            warnings[0]
        );
    }

    #[test]
    fn test_validation_accepts_all_documented_values() {
        for fo in &["jabref", "alphabetical"] {
            for so in &["citation_key", "none"] {
                let mut cfg = Config::default();
                cfg.save.field_order = fo.to_string();
                cfg.save.entry_sort_order = so.to_string();
                assert!(
                    cfg.validation_warnings().is_empty(),
                    "'{}'/'{}' must be accepted",
                    fo,
                    so
                );
            }
        }
    }
}
