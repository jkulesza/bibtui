use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use anyhow::{Context, Result};
use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind};
use indexmap::IndexMap;

use crate::bib::citekey::generate_citekey;
use crate::bib::jabref::serialize_group_tree;
use crate::bib::model::*;
use crate::bib::normalize::{
    cleanup_url, escape_ampersands, escape_underscores, latex_cleanup, normalize_date,
    normalize_isbn, normalize_month, normalize_page_numbers, ordinals_to_superscript,
    trim_field_whitespace, unicode_to_latex,
};
use crate::bib::parser::{build_database, parse_bib_file};
use crate::bib::writer::{
    merged_raw_fields, serialize_entry, serialize_entry_with, write_bib_file,
};
use crate::config::schema::{Config, SortConfig};
use crate::search::engine::SearchEngine;
use crate::search::filter::filter_by_group;
use crate::tui::components::citation_preview::CitationPreviewState;
use crate::tui::components::command_palette::CommandPaletteState;
use crate::tui::components::dialog::{DialogKind, DialogState};
use crate::tui::components::entry_detail::EntryDetailState;
use crate::tui::components::entry_list::EntryListState;
use crate::tui::components::field_editor::{collapse_newlines, EditingMode, FieldEditorState};
use crate::tui::components::group_tree::GroupTreeState;
use crate::tui::components::help::{HelpContext, HelpState};
use crate::tui::components::name_disambig::{
    NameCluster, NameDisambigState, NamePreview, NameVariant,
};
use crate::tui::components::search_bar::SearchBarState;
use crate::tui::components::settings::{SettingValue, SettingsState};
use crate::tui::components::validate_results::{ValidateResultsState, Violation};
use crate::tui::event::Events;
use crate::tui::keybindings::{build_user_bindings, is_ctrl_key, map_key, InputMode, UserBinding};
use crate::tui::screens::edit_screen::render_edit_screen;
use crate::tui::screens::main_screen::{render_main_screen, Focus};
use crate::tui::screens::settings_screen::render_settings_screen;
use crate::tui::theme::Theme;
use crate::tui::Term;
use crate::util::citation::format_citation_with;
use crate::util::clipboard::{Clipboard, SystemClipboard};
use crate::util::export::{export_csl_json, export_ris};
use crate::util::open::{
    effective_file_dir, parse_file_field, serialize_file_field, Opener, SystemOpener,
};
use yank::{YankChoice, YankUsage};

mod actions;
mod attachments;
mod completions;
mod dedup;
mod editing;
mod groups;
mod import;
mod library;
pub mod mcp;
mod name_disambig;
mod recovery;
mod save;
mod tasks;
mod yank;
pub use actions::Action;
use actions::{ExportKind, PendingAction, UndoItem, MAX_UNDO};
use attachments::describe_owners;
use completions::*;
use save::*;

/// Channel for a background DOI-from-metadata lookup: Ok((doi, url)) or an error message.
/// A metadata→DOI lookup's answer: what Crossref matched, or an error message.
type DoiFetchResult = Result<crate::util::import::crossref::MetadataMatch, String>;

/// The background tasks a new app uses. Tests never start real network
/// work: their tasks wait until the test finishes them (see
/// [`tasks::ManualTasks`]).
fn default_tasks() -> Box<dyn tasks::BackgroundTasks> {
    #[cfg(test)]
    {
        Box::new(tasks::ManualTasks::default())
    }
    #[cfg(not(test))]
    {
        Box::new(tasks::ThreadTasks)
    }
}
type DoiFetchReceiver = mpsc::Receiver<DoiFetchResult>;

pub struct App {
    pub database: Database,
    /// Effective configuration: built-in defaults < YAML < library settings.
    pub config: Config,
    /// The YAML layer (defaults plus config file plus in-session edits to
    /// settings the library does not override); what `E` exports.
    base_config: Config,
    /// Settings read from the library's metadata comments.
    library: crate::config::library::LibrarySettings,
    pub theme: Theme,
    pub bib_path: PathBuf,
    pub mode: InputMode,
    pub focus: Focus,
    pub show_groups: bool,
    pub show_braces: bool,
    pub render_latex: bool,
    pub dirty: bool,
    pub should_quit: bool,
    pub status_message: Option<String>,
    pub last_key: Option<char>,
    pub second_last_key: Option<char>,

    // Component states
    pub entry_list_state: EntryListState,
    pub group_tree_state: GroupTreeState,
    pub search_bar_state: SearchBarState,
    pub detail_state: Option<EntryDetailState>,
    pub detail_entry_key: Option<String>,
    pub field_editor_state: Option<FieldEditorState>,
    pub dialog_state: Option<DialogState>,
    pub command_palette_state: CommandPaletteState,
    pub citation_preview_state: Option<CitationPreviewState>,
    pub settings_state: Option<SettingsState>,
    pub last_settings_cursor: usize,
    pub validate_results_state: Option<ValidateResultsState>,
    pub name_disambig_state: Option<NameDisambigState>,
    pub dedup_review_state: Option<crate::tui::components::dedup::DedupReviewState>,
    pub dedup_merge_state: Option<crate::tui::components::dedup::DedupMergeState>,
    /// Key of an entry added with `a`; checked for duplicates when its
    /// detail view closes.
    pending_dup_check: Option<String>,
    pub help_state: Option<HelpState>,
    pub help_pre_mode: Option<InputMode>,

    // Search / sort
    pub search_engine: SearchEngine,
    pub filtered_indices: Option<Vec<usize>>,
    view_dirty: bool,
    /// Set by [`App::update_search`]: the next refresh only changes the
    /// query, so the worker may reuse its document snapshot unvalidated.
    query_only_refresh: bool,
    search_worker: crate::search::worker::SearchWorker,
    pending_search_selection: Option<String>,
    pending_search_group: Option<std::collections::HashSet<String>>,
    pub sorted_keys: Vec<String>,
    /// The sort in use: the configured default, or one chosen with `:sort`.
    /// Esc in Normal mode goes back to the default.
    pub sort: SortConfig,
    /// The configured default the last time `sort` was set to it.
    pub(super) applied_default_sort: SortConfig,
    /// File text of the entries duplicated since the last save.
    duplicated_raw: Vec<RawEntry>,

    // Pending action context
    pending_action: Option<PendingAction>,
    /// Tab-completion candidates for path editors (cycles on repeated Tab)
    path_completions: Vec<String>,
    path_completion_idx: usize,
    /// Raw indices of entries deleted this session (for sync on save)
    deleted_raw_indices: Vec<usize>,

    // Undo
    undo_stack: Vec<UndoItem>,
    /// Undo-stack depth at the time of the last save.  `None` when the save
    /// point has been pushed off the end of the capped stack (i.e. it can
    /// never be reached by undoing).
    save_generation: Option<usize>,

    // Import
    /// Receives the result of a background DOI/URL import fetch.
    pending_import: Option<mpsc::Receiver<crate::util::import::ImportResult>>,
    /// A finished import waiting for the current interaction (an open
    /// editor, dialog, prompt, ...) to end before it is shown.
    finished_import: Option<crate::util::import::ImportResult>,
    /// Background DOI-from-metadata lookup: the entry it was started for,
    /// and the receiver of (doi, url) or an error.
    pending_doi_fetch: Option<(import::DoiLookup, DoiFetchReceiver)>,
    /// A finished DOI lookup waiting, like `finished_import`, to be applied.
    finished_doi_fetch: Option<(import::DoiLookup, DoiFetchResult)>,
    /// Duplicate scan running in the background (the load check or `U`).
    duplicate_scan: Option<dedup::DuplicateScan>,

    /// Compiled user keybinding overrides from config.  Checked before
    /// built-in defaults in `handle_key`.
    user_bindings: Vec<UserBinding>,

    save_io: Box<dyn crate::util::persistence::SaveIo>,
    saved_contents: Option<Vec<u8>>,
    pending_save: Option<SavePlan>,

    // System integrations, swappable for tests
    pub clipboard: Box<dyn Clipboard>,
    pub opener: Box<dyn Opener>,
    /// Runs imports and DOI lookups (on threads; queued for tests).
    tasks: Box<dyn tasks::BackgroundTasks>,

    /// How often each `yy` picker choice has been used; orders the picker.
    yank_usage: YankUsage,
    /// Where `yank_usage` persists; `None` keeps counts in memory only.
    usage_path: Option<PathBuf>,
}

/// Entry types offered in the type-picker dialogs (add entry / change type).
const ENTRY_TYPE_CHOICES: &[&str] = &[
    "Article",
    "Book",
    "InProceedings",
    "TechReport",
    "PhdThesis",
    "MastersThesis",
    "Misc",
    "InBook",
    "InCollection",
    "Proceedings",
    "Unpublished",
    "Booklet",
    "Manual",
];

impl App {
    pub fn new(bib_path: PathBuf, config: Config) -> Result<Self> {
        // A path that doesn't exist yet opens a blank library; the file is
        // created on first save.
        let mut converted = false;
        let (raw, is_new_file, saved_contents) = if bib_path.exists() {
            let bytes = std::fs::read(&bib_path)
                .with_context(|| format!("Failed to read {}", bib_path.display()))?;
            let content;
            (content, converted) = crate::bib::encoding::decode(bytes.clone())
                .with_context(|| format!("Failed to read {}", bib_path.display()))?;
            let raw = parse_bib_file(&content)
                .with_context(|| format!("Failed to parse {}", bib_path.display()))?;
            (raw, false, Some(bytes))
        } else {
            (
                RawBibFile {
                    items: vec![],
                    ..Default::default()
                },
                true,
                None,
            )
        };
        let database = build_database(raw);

        // `config` is the YAML layer; library settings take precedence.
        let base_config = config;
        let library = crate::config::library::LibrarySettings::from_meta(&database.jabref_meta);
        let (config, mut library_warnings) =
            crate::config::library::apply_overrides(&base_config, &library.overrides());
        library_warnings.extend(library.warnings.iter().cloned());

        let theme = Theme::from_config(&config.theme);
        let group_tree_state = GroupTreeState::new(&database.groups);

        // Build sorted keys
        let sorted_keys = sort_entries(&database.entries, &config.display.default_sort);

        let show_groups = config.display.show_groups;
        let show_braces = config.display.show_braces;
        let render_latex = config.display.render_latex;
        let user_bindings = build_user_bindings(&config.keybindings);

        let default_sort = config.display.default_sort.clone();
        let mut status_message = if is_new_file {
            Some(format!(
                "New file: {} (created on first save)",
                bib_path.display()
            ))
        } else if database.duplicate_keys.is_empty() {
            None
        } else {
            Some(format!(
                "Warning: duplicate citation key(s) in file: {} — later copies renamed with a _dupN suffix (save to persist)",
                database.duplicate_keys.join(", ")
            ))
        };
        if converted {
            let warning = "Not a UTF-8 file: read as Windows-1252; saving converts it to UTF-8";
            status_message = Some(match status_message {
                Some(msg) => format!("{warning} | {msg}"),
                None => warning.to_string(),
            });
        }
        let config_warnings = config.validation_warnings();
        if !config_warnings.is_empty() {
            let warning = format!("Config warning: {}", config_warnings.join("; "));
            status_message = Some(match status_message {
                Some(msg) => format!("{} | {}", msg, warning),
                None => warning,
            });
        }
        if !library_warnings.is_empty() {
            let warning = format!("Library settings: {}", library_warnings.join("; "));
            status_message = Some(match status_message {
                Some(msg) => format!("{} | {}", msg, warning),
                None => warning,
            });
        }
        let parse_warnings = &database.raw_file.warnings;
        if !parse_warnings.is_empty() {
            let lines: Vec<String> = parse_warnings.iter().map(|w| w.line.to_string()).collect();
            let warning = format!(
                "Parse warning: skipped {} malformed item(s) at line(s) {} (bytes preserved; :warnings for details)",
                parse_warnings.len(),
                lines.join(", ")
            );
            status_message = Some(match status_message {
                Some(msg) => format!("{} | {}", msg, warning),
                None => warning,
            });
        }
        let value_warnings = database.value_warnings.len();
        if value_warnings > 0 {
            let warning = format!(
                "{} field value problem(s) (:warnings for details)",
                value_warnings
            );
            status_message = Some(match status_message {
                Some(msg) => format!("{} | {}", msg, warning),
                None => warning,
            });
        }
        // Tests never touch the user's real usage file.
        let usage_path = if cfg!(test) {
            None
        } else {
            yank::default_usage_path()
        };
        let mut app = App {
            database,
            config,
            base_config,
            library,
            theme,
            clipboard: Box::new(SystemClipboard),
            opener: Box::new(SystemOpener),
            tasks: default_tasks(),
            yank_usage: usage_path
                .as_deref()
                .map(YankUsage::load)
                .unwrap_or_default(),
            usage_path,
            save_io: Box::new(crate::util::persistence::FileSaveIo),
            saved_contents,
            pending_save: None,
            bib_path,
            mode: InputMode::Normal,
            focus: Focus::List,
            show_groups,
            show_braces,
            render_latex,
            dirty: false,
            should_quit: false,
            status_message,
            last_key: None,
            second_last_key: None,
            entry_list_state: EntryListState::new(),
            group_tree_state,
            search_bar_state: SearchBarState::new(),
            detail_state: None,
            detail_entry_key: None,
            field_editor_state: None,
            dialog_state: None,
            command_palette_state: CommandPaletteState::new(),
            citation_preview_state: None,
            settings_state: None,
            last_settings_cursor: 0,
            validate_results_state: None,
            name_disambig_state: None,
            dedup_review_state: None,
            dedup_merge_state: None,
            pending_dup_check: None,
            help_state: None,
            help_pre_mode: None,
            search_engine: SearchEngine::new(),
            filtered_indices: None,
            view_dirty: false,
            query_only_refresh: false,
            search_worker: Default::default(),
            pending_search_selection: None,
            pending_search_group: None,
            sorted_keys,
            sort: default_sort.clone(),
            applied_default_sort: default_sort,
            duplicated_raw: Vec::new(),
            pending_action: None,
            path_completions: Vec::new(),
            path_completion_idx: 0,
            deleted_raw_indices: Vec::new(),
            undo_stack: Vec::new(),
            save_generation: Some(0),
            pending_import: None,
            finished_import: None,
            pending_doi_fetch: None,
            finished_doi_fetch: None,
            duplicate_scan: None,
            user_bindings,
        };
        app.report_duplicates_on_load();
        if let Some(notice) = app.recovery_notice() {
            app.status_message = Some(match app.status_message.take() {
                Some(message) => format!("{notice} | {message}"),
                None => notice,
            });
        }

        Ok(app)
    }

    /// Create an empty app when no bib file is provided.
    /// The path prompt is shown immediately on first render.
    pub fn new_empty(config: Config) -> Result<Self> {
        let database = build_database(crate::bib::model::RawBibFile {
            items: vec![],
            ..Default::default()
        });
        let theme = Theme::from_config(&config.theme);
        let group_tree_state = GroupTreeState::new(&database.groups);
        let sorted_keys = sort_entries(&database.entries, &config.display.default_sort);
        let show_groups = config.display.show_groups;
        let show_braces = config.display.show_braces;
        let render_latex = config.display.render_latex;
        let user_bindings = build_user_bindings(&config.keybindings);
        let default_sort = config.display.default_sort.clone();

        // Tests never touch the user's real usage file.
        let usage_path = if cfg!(test) {
            None
        } else {
            yank::default_usage_path()
        };
        let app = App {
            database,
            base_config: config.clone(),
            config,
            library: Default::default(),
            theme,
            clipboard: Box::new(SystemClipboard),
            opener: Box::new(SystemOpener),
            tasks: default_tasks(),
            yank_usage: usage_path
                .as_deref()
                .map(YankUsage::load)
                .unwrap_or_default(),
            usage_path,
            save_io: Box::new(crate::util::persistence::FileSaveIo),
            saved_contents: None,
            pending_save: None,
            bib_path: PathBuf::new(), // filled in when the user confirms a path
            mode: InputMode::Editing,
            focus: Focus::List,
            show_groups,
            show_braces,
            render_latex,
            dirty: false,
            should_quit: false,
            status_message: None,
            last_key: None,
            second_last_key: None,
            entry_list_state: EntryListState::new(),
            group_tree_state,
            search_bar_state: SearchBarState::new(),
            detail_state: None,
            detail_entry_key: None,
            field_editor_state: Some(FieldEditorState::for_path("Save new library as", "")),
            dialog_state: None,
            command_palette_state: CommandPaletteState::new(),
            citation_preview_state: None,
            settings_state: None,
            last_settings_cursor: 0,
            validate_results_state: None,
            name_disambig_state: None,
            dedup_review_state: None,
            dedup_merge_state: None,
            pending_dup_check: None,
            help_state: None,
            help_pre_mode: None,
            search_engine: SearchEngine::new(),
            filtered_indices: None,
            view_dirty: false,
            query_only_refresh: false,
            search_worker: Default::default(),
            pending_search_selection: None,
            pending_search_group: None,
            sorted_keys,
            sort: default_sort.clone(),
            applied_default_sort: default_sort,
            duplicated_raw: Vec::new(),
            pending_action: Some(PendingAction::NewFile),
            path_completions: Vec::new(),
            path_completion_idx: 0,
            deleted_raw_indices: Vec::new(),
            undo_stack: Vec::new(),
            save_generation: Some(0),
            pending_import: None,
            finished_import: None,
            pending_doi_fetch: None,
            finished_doi_fetch: None,
            duplicate_scan: None,
            user_bindings,
        };

        Ok(app)
    }

    pub fn run(&mut self, terminal: &mut Term) -> Result<()> {
        // Always draw on the first frame, then only when something changes.
        let mut needs_redraw = true;
        let events = Events::listen()?;
        while !self.should_quit {
            if crate::tui::event::end_requested() {
                anyhow::bail!("bibtui was ended from outside");
            }
            if needs_redraw {
                terminal.draw(|f| self.render(f))?;
                needs_redraw = false;
            }
            if let Some(event) = events.next(Duration::from_millis(100))? {
                self.handle_event(event);
                needs_redraw = true;
            }
            if self.poll_search() {
                needs_redraw = true;
            }
            if self.poll_background_tasks() {
                needs_redraw = true;
            }
        }
        Ok(())
    }

    fn render(&mut self, f: &mut ratatui::Frame) {
        if self.view_dirty {
            self.refresh_view();
        }
        if self.settings_state.is_some() {
            render_settings_screen(f, self);
        } else if self.detail_state.is_some() {
            render_edit_screen(f, self);
        } else {
            render_main_screen(f, self);
        }
    }

    fn handle_event(&mut self, event: Event) {
        match event {
            Event::Key(key) => self.handle_key(key),
            Event::Paste(text) => self.handle_paste(&text),
            Event::Resize(_, _) => {} // Ratatui handles resize automatically
            _ => {}
        }
    }

    /// Handle a bracketed-paste event. Newlines are collapsed into single
    /// spaces so a multi-line paste (e.g. a title copied from a PDF) lands
    /// in one field instead of the first newline confirming the edit.
    fn handle_paste(&mut self, text: &str) {
        let text = collapse_newlines(text);
        if text.is_empty() {
            return;
        }
        if let Some(ref mut editor) = self.field_editor_state {
            editor.save_undo_snapshot();
            if editor.editing_mode == EditingMode::Normal && !editor.editing_name {
                editor.put(&text);
            } else {
                for c in text.chars() {
                    editor.push_char(c);
                }
            }
            self.update_field_completions();
            return;
        }
        match self.mode {
            InputMode::Search => {
                self.search_bar_state
                    .query
                    .insert_str(self.search_bar_state.cursor, &text);
                self.search_bar_state.cursor += text.len();
                self.update_search();
            }
            InputMode::DetailSearch => {
                for c in text.chars() {
                    self.handle_action(Action::DetailSearchChar(c));
                }
            }
            InputMode::Command => {
                for c in text.chars() {
                    self.handle_action(Action::CommandChar(c));
                }
            }
            _ => {}
        }
    }

    fn handle_key(&mut self, mut key: KeyEvent) {
        if key.kind == KeyEventKind::Release {
            return;
        }
        let repeat = key.kind == KeyEventKind::Repeat;
        key.kind = KeyEventKind::Press; // user bindings describe keys, not backend event kinds

        // Track last key for multi-key combos (gg, dd, yy, dt{c}, df{c}, …)
        let last = if repeat { None } else { self.last_key };
        let second_last = if repeat { None } else { self.second_last_key };

        // Update key-history tracking.  Only char keys advance the chain;
        // non-char keys (arrows, Esc, …) reset both slots.
        if !repeat {
            match key.code {
                KeyCode::Char(c) if !is_ctrl_key(&key) => {
                    self.second_last_key = self.last_key;
                    self.last_key = Some(c);
                }
                _ => {
                    self.second_last_key = None;
                    self.last_key = None;
                }
            }
        }

        let is_message_dialog = matches!(
            self.dialog_state.as_ref().map(|d| &d.kind),
            Some(DialogKind::Message { .. })
        );
        let edit_normal = matches!(self.mode, InputMode::Editing)
            && self
                .field_editor_state
                .as_ref()
                .map(|e| e.editing_mode == EditingMode::Normal && !e.editing_name)
                .unwrap_or(false);

        // User-configured bindings override built-in defaults.
        let current_mode = self.mode.clone();
        if let Some(action) = self
            .user_bindings
            .iter()
            .find(|(m, k, _)| *m == current_mode && *k == key)
            .map(|(_, _, a)| a.clone())
        {
            if let Some(action) = action {
                self.dispatch_key_action(action, repeat);
            }
            return;
        }

        if let Some(action) = map_key(
            key,
            &self.mode,
            second_last,
            last,
            is_message_dialog,
            edit_normal,
        ) {
            self.dispatch_key_action(action, repeat);
        }
    }

    fn dispatch_key_action(&mut self, action: Action, repeat: bool) {
        // The keys so far made a complete command: the next key starts anew
        // (`fd` then `w` is not `dw`).
        if !repeat {
            self.last_key = None;
            self.second_last_key = None;
        }
        // Repeats support navigation and text editing, but cannot finish a
        // multi-key command or repeat destructive library/dialog actions.
        if !repeat
            || matches!(
                action,
                Action::MoveDown
                    | Action::MoveUp
                    | Action::PageDown
                    | Action::PageUp
                    | Action::EditCursorLeft
                    | Action::EditCursorRight
                    | Action::EditCursorUp
                    | Action::EditCursorDown
                    | Action::EditCursorHome
                    | Action::EditCursorEnd
                    | Action::EditChar(_)
                    | Action::EditBackspace
                    | Action::EditDelete
                    | Action::SearchChar(_)
                    | Action::SearchBackspace
                    | Action::DetailSearchChar(_)
                    | Action::DetailSearchBackspace
                    | Action::CommandChar(_)
                    | Action::CommandBackspace
                    | Action::SettingsMoveDown
                    | Action::SettingsMoveUp
                    | Action::SettingsPageDown
                    | Action::SettingsPageUp
            )
        {
            self.handle_action(action);
        }
    }

    fn handle_action(&mut self, action: Action) {
        // Clear status message on any action
        self.status_message = None;

        if self.dedup_navigation(&action) {
            return;
        }

        match action {
            Action::MoveDown => {
                if let Some(ref mut nds) = self.name_disambig_state {
                    if let Some(ref mut preview) = nds.preview {
                        if preview.scroll + 1 < preview.entries.len() {
                            preview.scroll += 1;
                        }
                    } else {
                        nds.move_down();
                    }
                } else if let Some(ref mut vrs) = self.validate_results_state {
                    // Use the viewport height recorded by the last render;
                    // 24 is only the pre-first-render fallback.
                    let inner_height = vrs.last_viewport_height.unwrap_or(24);
                    let total = vrs.violations.len() * 4;
                    vrs.scroll_down(inner_height, total);
                } else {
                    self.move_cursor(1);
                    if self.citation_preview_state.is_some() {
                        self.show_citation_preview();
                    }
                }
            }
            Action::MoveUp => {
                if let Some(ref mut nds) = self.name_disambig_state {
                    if let Some(ref mut preview) = nds.preview {
                        preview.scroll = preview.scroll.saturating_sub(1);
                    } else {
                        nds.move_up();
                    }
                } else if let Some(ref mut vrs) = self.validate_results_state {
                    vrs.scroll_up();
                } else {
                    self.move_cursor(-1);
                    if self.citation_preview_state.is_some() {
                        self.show_citation_preview();
                    }
                }
            }
            Action::MoveToTop => {
                if let Some(ref mut nds) = self.name_disambig_state {
                    nds.cursor = 0;
                } else {
                    self.move_to_top();
                }
            }
            Action::MoveToBottom => {
                if let Some(ref mut nds) = self.name_disambig_state {
                    if !nds.clusters.is_empty() {
                        nds.cursor = nds.clusters.len() - 1;
                    }
                } else {
                    self.move_to_bottom();
                }
            }
            Action::PageDown => {
                if let Some(ref mut nds) = self.name_disambig_state {
                    nds.page_down();
                } else {
                    self.move_cursor(20);
                }
            }
            Action::PageUp => {
                if let Some(ref mut nds) = self.name_disambig_state {
                    nds.page_up();
                } else {
                    self.move_cursor(-20);
                }
            }
            Action::ResetSort => {
                if self.cancel_duplicate_review() {
                    // Esc while `U` is still searching cancels the search.
                } else if self.filtered_indices.is_some() {
                    // Active search filter: ESC clears it and returns to full list
                    self.group_tree_state.active_group = None;
                    self.group_tree_state.active_path = None;
                    self.search_bar_state.clear();
                    self.refresh_view();
                    self.entry_list_state.select(0);
                    self.status_message = Some("Search cleared".to_string());
                } else {
                    let default = self.config.display.default_sort.clone();
                    if self.sort != default {
                        self.sort = default.clone();
                        self.refresh_view();
                        self.entry_list_state.select(0);
                        let dir = if default.ascending { "↑" } else { "↓" };
                        self.status_message =
                            Some(format!("Sort reset to default: {} {}", default.field, dir));
                    }
                }
            }
            Action::EnterSearch => {
                self.mode = InputMode::Search;
                self.search_bar_state.clear();
                self.update_search();
            }
            Action::ExitSearch => {
                self.mode = InputMode::Normal;
                self.search_bar_state.clear();
                self.refresh_view();
                self.entry_list_state.select(0);
            }
            Action::ConfirmSearch => {
                self.mode = InputMode::Normal;
                // Keep filtered results
            }
            Action::SearchChar(c) => {
                self.search_bar_state.push_char(c);
                self.update_search();
            }
            Action::SearchBackspace => {
                self.search_bar_state.backspace();
                self.update_search();
            }
            Action::OpenDetail => self.open_detail(),
            Action::CloseDetail => {
                // If a search is active, Esc first clears the search; second Esc closes detail.
                let has_search = self
                    .detail_state
                    .as_ref()
                    .map(|d| !d.search_query.is_empty())
                    .unwrap_or(false);
                if has_search {
                    if let Some(ref mut detail) = self.detail_state {
                        detail.clear_search();
                    }
                } else {
                    let closing = self.detail_entry_key.clone();
                    self.close_detail();
                    if let Some(key) = self.pending_dup_check.take() {
                        if closing.as_deref() == Some(key.as_str()) {
                            self.offer_duplicate_merge(&key);
                        }
                    }
                }
            }
            Action::EnterDetailSearch => {
                if let Some(ref mut detail) = self.detail_state {
                    detail.clear_search();
                }
                self.mode = InputMode::DetailSearch;
            }
            Action::ExitDetailSearch => {
                self.mode = InputMode::Detail;
            }
            Action::DetailSearchChar(c) => {
                if let Some(ref mut detail) = self.detail_state {
                    detail.push_search_char(c);
                }
            }
            Action::DetailSearchBackspace => {
                if let Some(ref mut detail) = self.detail_state {
                    detail.search_backspace();
                    if detail.search_query.is_empty() {
                        self.mode = InputMode::Detail;
                    }
                }
            }
            Action::DetailNextMatch => {
                if let Some(ref mut detail) = self.detail_state {
                    detail.next_match();
                }
            }
            Action::DetailPrevMatch => {
                if let Some(ref mut detail) = self.detail_state {
                    detail.prev_match();
                }
            }
            Action::EditField => self.start_edit_field(),
            Action::AddField => {
                self.field_editor_state = Some(FieldEditorState::new_field());
                self.mode = InputMode::Editing;
                // (completions start empty; they populate as the user types a prefix)
            }
            Action::AddFileAttachment => self.start_add_file_attachment(),
            Action::DeleteField => self.delete_field(),
            Action::EditGroups => self.start_edit_groups(),
            Action::RegenCitekey => self.regen_citekey(),
            Action::RegenAllCitekeys => self.regen_all_citekeys(),
            Action::SyncFilenames => self.request_sync_filenames(),
            Action::ConfirmEdit => self.confirm_edit(),
            Action::CancelEdit => {
                let is_new_file = matches!(self.pending_action, Some(PendingAction::NewFile));
                self.field_editor_state = None;
                self.pending_action = None;
                if is_new_file {
                    // No path chosen — nothing to work with; exit cleanly.
                    self.should_quit = true;
                } else {
                    self.mode = if self.settings_state.is_some() {
                        InputMode::Settings
                    } else if self.detail_state.is_some() {
                        InputMode::Detail
                    } else {
                        InputMode::Normal
                    };
                }
            }
            Action::EditChar(c) => {
                if let Some(ref mut editor) = self.field_editor_state {
                    editor.push_char(c);
                }
                self.update_field_completions();
            }
            Action::EditBackspace => {
                if let Some(ref mut editor) = self.field_editor_state {
                    editor.backspace();
                }
                self.update_field_completions();
            }
            Action::EditDelete => {
                if let Some(ref mut editor) = self.field_editor_state {
                    editor.save_undo_snapshot();
                    editor.delete();
                    // In Normal mode, clamp cursor if we deleted the last char
                    if editor.editing_mode == EditingMode::Normal
                        && !editor.value.is_empty()
                        && editor.cursor >= editor.value.len()
                    {
                        editor.cursor = editor
                            .value
                            .char_indices()
                            .last()
                            .map(|(i, _)| i)
                            .unwrap_or(0);
                    }
                }
                self.update_field_completions();
            }
            Action::EditCursorLeft => {
                if let Some(ref mut editor) = self.field_editor_state {
                    if editor.is_month {
                        editor.month_navigate(-1);
                    } else {
                        editor.cursor_left();
                    }
                }
            }
            Action::EditCursorRight => {
                if let Some(ref mut editor) = self.field_editor_state {
                    if editor.is_month {
                        editor.month_navigate(1);
                    } else {
                        editor.cursor_right();
                    }
                }
            }
            Action::EditCursorUp => {
                if let Some(ref mut editor) = self.field_editor_state {
                    if editor.is_month {
                        editor.month_navigate(-6);
                    }
                }
            }
            Action::EditCursorDown => {
                if let Some(ref mut editor) = self.field_editor_state {
                    if editor.is_month {
                        editor.month_navigate(6);
                    }
                }
            }
            Action::EditCursorHome => {
                if let Some(ref mut editor) = self.field_editor_state {
                    editor.cursor_home();
                }
            }
            Action::EditCursorEnd => {
                if let Some(ref mut editor) = self.field_editor_state {
                    editor.cursor_end();
                }
            }
            Action::AddEntry => {
                if self.focus == Focus::Groups && self.show_groups {
                    self.start_add_group();
                } else {
                    self.start_add_entry();
                }
            }
            Action::DeleteEntry => {
                if self.focus == Focus::Groups && self.show_groups {
                    self.start_delete_group();
                } else {
                    self.start_delete_entry();
                }
            }
            Action::DuplicateEntry => self.duplicate_entry(),
            Action::YankCitekey => self.yank_citekey(),
            Action::ToggleGroups => {
                self.show_groups = !self.show_groups;
            }
            Action::FocusGroups => {
                self.show_groups = true;
                self.focus = Focus::Groups;
            }
            Action::RenameGroup => {
                if self.focus == Focus::Groups && self.show_groups {
                    self.start_rename_group();
                }
            }
            Action::FocusList => {
                self.focus = Focus::List;
            }
            // fixes #11: Space only previews, never selects group
            Action::ShowCitationPreview => {
                self.show_citation_preview();
            }
            Action::CloseCitationPreview => {
                self.citation_preview_state = None;
                self.mode = InputMode::Normal;
            }
            Action::YankCitationPreview => {
                if let Some(state) = &self.citation_preview_state {
                    let text = state.citation.clone();
                    let key = state.entry_key.clone();
                    match self.clipboard.copy(&text) {
                        Ok(()) => {
                            self.status_message =
                                Some(format!("Copied citation for '{}' to clipboard", key))
                        }
                        Err(e) => self.status_message = Some(format!("Clipboard error: {}", e)),
                    }
                }
            }
            Action::Validate => {
                let violations = self.compute_violations();
                let count = violations.len();
                self.validate_results_state = Some(ValidateResultsState::new(violations));
                self.mode = InputMode::ValidateResults;
                if count == 0 {
                    self.status_message = Some("All entries are valid".to_string());
                } else {
                    self.status_message = Some(format!("{} field(s) would change on save", count));
                }
            }
            Action::CloseValidateResults => {
                self.validate_results_state = None;
                self.mode = InputMode::Normal;
            }
            Action::DisambiguateNames => {
                let clusters = self.build_name_clusters();
                let count = clusters.len();
                self.name_disambig_state = Some(NameDisambigState::new(clusters));
                self.mode = InputMode::NameDisambig;
                if count == 0 {
                    self.status_message = Some("No similar author names found".to_string());
                } else {
                    self.status_message = Some(format!(
                        "{} cluster{} of similar names",
                        count,
                        if count == 1 { "" } else { "s" },
                    ));
                }
            }
            Action::CloseNameDisambig => {
                if let Some(ref mut nds) = self.name_disambig_state {
                    if nds.preview.is_some() {
                        nds.preview = None;
                        return;
                    }
                }
                self.name_disambig_state = None;
                self.mode = InputMode::Normal;
            }
            Action::DisambigCycleVariant => {
                if let Some(ref mut state) = self.name_disambig_state {
                    state.cycle_variant();
                }
            }
            Action::DisambigCycleVariantReverse => {
                if let Some(ref mut state) = self.name_disambig_state {
                    state.cycle_variant_reverse();
                }
            }
            Action::DisambigPreview => {
                if let Some(ref mut nds) = self.name_disambig_state {
                    if nds.preview.is_some() {
                        // Toggle off
                        nds.preview = None;
                    } else if let Some(cluster) = nds.clusters.get(nds.cursor) {
                        let variant_name = cluster.variants[cluster.selected_variant].name.clone();
                        let mut entries: Vec<String> = Vec::new();
                        for (key, entry) in &self.database.entries {
                            for &field in Self::NAME_FIELDS {
                                if let Some(val) = entry.fields.get(field) {
                                    let has_name = crate::util::author::split_name_list(val)
                                        .into_iter()
                                        .any(|n| n == variant_name);
                                    if has_name {
                                        let title =
                                            entry.fields.get("title").cloned().unwrap_or_default();
                                        entries.push(format!("{} — {}", key, title));
                                        break;
                                    }
                                }
                            }
                        }
                        entries.sort();
                        nds.preview = Some(NamePreview {
                            variant_name,
                            entries,
                            scroll: 0,
                        });
                    }
                }
            }
            Action::DisambigRemoveVariant => {
                if let Some(ref mut state) = self.name_disambig_state {
                    state.remove_variant();
                    if state.clusters.is_empty() {
                        self.name_disambig_state = None;
                        self.mode = InputMode::Normal;
                        self.status_message = Some("All clusters removed".to_string());
                    }
                }
            }
            Action::ApplyNameDisambig => {
                self.apply_name_disambiguation();
            }
            Action::FindDuplicates => self.open_duplicate_review(),
            Action::CloseDedup => self.close_dedup(),
            Action::DedupReconcile => self.reconcile_duplicate_cluster(),
            Action::DedupIgnore => self.ignore_duplicate_cluster(),
            Action::DedupPickNext => {
                if let Some(ref mut state) = self.dedup_merge_state {
                    state.pick_step(1);
                }
            }
            Action::DedupPickPrev => {
                if let Some(ref mut state) = self.dedup_merge_state {
                    state.pick_step(-1);
                }
            }
            Action::DedupPick(member) => {
                if let Some(ref mut state) = self.dedup_merge_state {
                    state.pick(member);
                }
            }
            Action::DedupCycleSurvivor => {
                if let Some(ref mut state) = self.dedup_merge_state {
                    state.cycle_survivor();
                }
            }
            Action::DedupRegenKey => self.regen_merge_key(),
            Action::ApplyMerge => self.apply_merge(),
            Action::EnterCommand => {
                self.mode = InputMode::Command;
                self.command_palette_state.clear();
            }
            Action::ExitCommand => {
                self.mode = InputMode::Normal;
            }
            Action::ExecuteCommand => self.execute_command(),
            Action::CommandChar(c) => {
                self.command_palette_state.push_char(c);
                self.update_sort_completions();
            }
            Action::CommandBackspace => {
                self.command_palette_state.backspace();
                if self.command_palette_state.input.is_empty() {
                    self.mode = InputMode::Normal;
                }
                self.update_sort_completions();
            }
            Action::CommandTabComplete => self.do_sort_tab_complete_dir(true),
            Action::CommandTabCompleteReverse => self.do_sort_tab_complete_dir(false),
            Action::DialogConfirm => self.handle_dialog_confirm(),
            Action::DialogCancel => {
                self.pending_save = None;
                self.dialog_state = None;
                self.pending_action = None;
                self.mode = if self.settings_state.is_some() {
                    InputMode::Settings
                } else if self.detail_state.is_some() {
                    InputMode::Detail
                } else if self.dedup_review_state.is_some() {
                    InputMode::DedupReview
                } else {
                    InputMode::Normal
                };
            }
            Action::DialogToggle => {
                if let Some(ref mut dialog) = self.dialog_state {
                    dialog.toggle_selected();
                }
            }
            Action::DialogHotkey(c) => {
                let idx = self.dialog_state.as_ref().and_then(|d| d.hotkey_index(c));
                if let (Some(idx), Some(dialog)) = (idx, self.dialog_state.as_mut()) {
                    dialog.select(idx);
                    self.handle_dialog_confirm();
                }
            }
            Action::DialogYank => {
                if let Some(ref dialog) = self.dialog_state {
                    if let DialogKind::Message { message, .. } = &dialog.kind {
                        let text = message.clone();
                        match self.clipboard.copy(&text) {
                            Ok(()) => {
                                self.status_message =
                                    Some("Error message copied to clipboard".to_string())
                            }
                            Err(e) => self.status_message = Some(format!("Clipboard error: {}", e)),
                        }
                    }
                }
            }
            Action::ShowHelp => {
                let context = match self.mode {
                    InputMode::Detail | InputMode::DetailSearch | InputMode::Editing => {
                        HelpContext::Detail
                    }
                    _ => HelpContext::EntryList,
                };
                self.help_pre_mode = Some(self.mode.clone());
                self.help_state = Some(HelpState { context });
                self.mode = InputMode::Help;
            }
            Action::CloseHelp => {
                self.help_state = None;
                self.mode = self.help_pre_mode.take().unwrap_or(InputMode::Normal);
            }

            // ── Vim modal editing ──
            Action::EditUndo
            | Action::EditPut
            | Action::EditYank
            | Action::EditEnterNormal
            | Action::EditEnterInsert
            | Action::EditEnterInsertAfter
            | Action::EditEnterInsertAtEnd
            | Action::EditEnterInsertAtHome
            | Action::EditEnterReplace
            | Action::EditMoveWordFwd
            | Action::EditMoveWordBwd
            | Action::EditMoveWordEnd
            | Action::EditMoveBigWordFwd
            | Action::EditMoveBigWordBwd
            | Action::EditMoveBigWordEnd
            | Action::EditDeleteWordFwd
            | Action::EditDeleteToEnd
            | Action::EditChangeToEnd
            | Action::EditSubstituteChar
            | Action::EditSubstituteLine
            | Action::EditToggleCase
            | Action::EditReplaceChar(_)
            | Action::EditFindCharFwd(_)
            | Action::EditFindCharBwd(_)
            | Action::EditFindToCharFwd(_)
            | Action::EditFindToCharBwd(_)
            | Action::EditDeleteToChar(_)
            | Action::EditDeleteThroughChar(_)
            | Action::EditDeleteToCharBack(_)
            | Action::EditDeleteThroughCharBack(_)
            | Action::EditDeleteCharBack
            | Action::EditDeleteWordBack
            | Action::EditDeleteToHome
            | Action::EditConfirmAndMoveDown
            | Action::EditConfirmAndMoveUp => self.handle_field_editor_action(action),

            Action::TitlecaseField => self.titlecase_selected_field(),
            Action::NormalizeNames => self.normalize_names_field(),
            Action::SyncEntryFilename => self.sync_entry_filename(),
            Action::ChangeEntryType => self.start_change_entry_type(),
            Action::OpenFile => self.open_file(),
            Action::OpenWeb => self.open_web(),
            Action::ToggleBraces => {
                self.show_braces = !self.show_braces;
                self.status_message = Some(if self.show_braces {
                    "Braces shown".to_string()
                } else {
                    "Braces hidden".to_string()
                });
            }
            Action::ToggleLatex => {
                self.render_latex = !self.render_latex;
                self.status_message = Some(if self.render_latex {
                    "LaTeX rendering on".to_string()
                } else {
                    "LaTeX rendering off".to_string()
                });
            }
            Action::Undo => self.undo(),

            // ── Import / Export ──
            Action::ImportEntry => self.start_import_entry(),
            Action::ExportJson => {
                self.field_editor_state = Some(FieldEditorState::for_path(
                    "Export path (CSL-JSON)",
                    "export.json",
                ));
                self.pending_action = Some(PendingAction::ExportJson);
                self.mode = InputMode::Editing;
            }
            Action::ExportRis => {
                self.field_editor_state = Some(FieldEditorState::for_path(
                    "Export path (RIS)",
                    "export.ris",
                ));
                self.pending_action = Some(PendingAction::ExportRis);
                self.mode = InputMode::Editing;
            }

            // ── Settings ──
            Action::EnterSettings
            | Action::ExitSettings
            | Action::SettingsMoveDown
            | Action::SettingsMoveUp
            | Action::SettingsMoveToTop
            | Action::SettingsMoveToBottom
            | Action::SettingsPageDown
            | Action::SettingsPageUp
            | Action::SettingsToggle
            | Action::SettingsEdit
            | Action::SettingsAddFieldGroup
            | Action::SettingsDeleteFieldGroup
            | Action::SettingsRenameFieldGroup
            | Action::SettingsExport
            | Action::SettingsExportLibrary
            | Action::SettingsImport => self.handle_settings_action(action),
            Action::EditTabComplete => self.do_field_tab_complete_dir(true),
            Action::EditTabCompleteReverse => self.do_field_tab_complete_dir(false),
        }
        if self.view_dirty {
            self.refresh_view();
        }
    }

    // ── Navigation ──

    fn move_cursor(&mut self, delta: i32) {
        // When a dialog is open, navigate its list instead
        if let Some(ref mut dialog) = self.dialog_state {
            let count = dialog.option_count();
            if count == 0 {
                return;
            }
            let current = dialog.selected() as i32;
            let new = (current + delta).clamp(0, count as i32 - 1) as usize;
            dialog.select(new);
            return;
        }

        if self.focus == Focus::Groups && self.show_groups {
            let count = self.group_tree_state.flat_items.len();
            if count == 0 {
                return;
            }
            let current = self.group_tree_state.selected() as i32;
            let new = (current + delta).clamp(0, count as i32 - 1) as usize;
            self.group_tree_state.select(new);
            return;
        }

        if let Some(ref mut detail) = self.detail_state {
            detail.move_selection(delta);
            return;
        }

        let count = self.visible_entry_count();
        if count == 0 {
            return;
        }
        let current = self.entry_list_state.selected() as i32;
        let new = (current + delta).clamp(0, count as i32 - 1) as usize;
        self.entry_list_state.select(new);
    }

    fn move_to_top(&mut self) {
        if let Some(ref mut dialog) = self.dialog_state {
            if dialog.option_count() > 0 {
                dialog.select(0);
            }
        } else if self.focus == Focus::Groups && self.show_groups {
            self.group_tree_state.select(0);
        } else if let Some(ref mut detail) = self.detail_state {
            detail.move_to_top();
        } else {
            self.entry_list_state.select(0);
        }
    }

    fn move_to_bottom(&mut self) {
        if let Some(ref mut dialog) = self.dialog_state {
            let count = dialog.option_count();
            if count > 0 {
                dialog.select(count - 1);
            }
        } else if self.focus == Focus::Groups && self.show_groups {
            let count = self.group_tree_state.flat_items.len();
            if count > 0 {
                self.group_tree_state.select(count - 1);
            }
        } else if let Some(ref mut detail) = self.detail_state {
            detail.move_to_bottom();
        } else {
            let count = self.visible_entry_count();
            if count > 0 {
                self.entry_list_state.select(count - 1);
            }
        }
    }

    // ── Search ──

    fn update_search(&mut self) {
        self.query_only_refresh = true;
        self.refresh_view();
        self.pending_search_selection = None;
        self.entry_list_state.select(0);
    }

    /// Rebuild sort and all active filters together. Stored offsets never
    /// survive a change to the vector they index. Preserve selection by key.
    fn refresh_view(&mut self) {
        // While an entry is open in the editor, the list follows that entry
        // (it may have been renamed, re-sorted, or newly added) so the cursor
        // lands on it when the editor closes.
        let selected = self
            .detail_entry_key
            .clone()
            .or_else(|| self.selected_entry_key())
            .or_else(|| self.pending_search_selection.clone());
        let old_position = self.entry_list_state.selected();
        // Any refresh other than a pure query change (including one with a
        // mutation still pending) revalidates cached search documents, so
        // cache correctness never depends on how an entry was modified.
        let documents_may_have_changed =
            self.view_dirty || !std::mem::take(&mut self.query_only_refresh);
        // Keep showing the current results while a background search runs,
        // instead of flashing an empty list.
        let previous_visible: Option<Vec<String>> = self.filtered_indices.as_ref().map(|indices| {
            indices
                .iter()
                .filter_map(|&index| self.sorted_keys.get(index).cloned())
                .collect()
        });
        self.sorted_keys = sort_entries(&self.database.entries, &self.sort);
        let entries: Vec<&Entry> = self
            .sorted_keys
            .iter()
            .filter_map(|key| self.database.entries.get(key))
            .collect();
        let group = self
            .group_tree_state
            .active_path
            .as_deref()
            .and_then(|path| groups::find_group_node_by_path(&self.database.groups.root, path));
        let group_indices = group.map(|node| filter_by_group(&entries, node));
        if let Some(node) = group {
            self.group_tree_state.active_group = Some(node.group.name.clone());
        } else {
            self.group_tree_state.active_group = None;
            self.group_tree_state.active_path = None;
        }
        self.search_worker.cancel();
        self.search_bar_state.searching = false;
        self.pending_search_group = None;
        self.pending_search_selection = None;
        self.filtered_indices = if self.search_bar_state.query.is_empty() {
            group_indices
        } else if entries.len() > crate::search::worker::BACKGROUND_THRESHOLD {
            self.pending_search_group = group_indices.as_ref().map(|indices| {
                indices
                    .iter()
                    .map(|&index| entries[index].citation_key.clone())
                    .collect()
            });
            self.pending_search_selection = selected.clone();
            self.search_worker.submit(
                &entries,
                &self.search_bar_state.query,
                documents_may_have_changed,
            );
            self.search_bar_state.searching = true;
            Some(match previous_visible {
                Some(keys) => {
                    let positions: std::collections::HashMap<&str, usize> = self
                        .sorted_keys
                        .iter()
                        .enumerate()
                        .map(|(index, key)| (key.as_str(), index))
                        .collect();
                    keys.iter()
                        .filter_map(|key| positions.get(key.as_str()).copied())
                        .collect()
                }
                None => group_indices.unwrap_or_else(|| (0..entries.len()).collect()),
            })
        } else {
            let allowed = group_indices.map(|indices| {
                indices
                    .into_iter()
                    .collect::<std::collections::HashSet<_>>()
            });
            Some(
                self.search_engine
                    .search(&entries, &self.search_bar_state.query)
                    .into_iter()
                    .map(|(index, _)| index)
                    .filter(|index| {
                        allowed
                            .as_ref()
                            .is_none_or(|allowed| allowed.contains(index))
                    })
                    .collect(),
            )
        };
        let count = self.visible_entry_count();
        self.search_bar_state.result_count = count;
        let selected_index = selected.and_then(|key| {
            if let Some(indices) = &self.filtered_indices {
                indices.iter().position(|&i| self.sorted_keys[i] == key)
            } else {
                self.sorted_keys
                    .iter()
                    .position(|candidate| *candidate == key)
            }
        });
        self.entry_list_state
            .select(selected_index.unwrap_or(old_position.min(count.saturating_sub(1))));
        self.view_dirty = false;
    }

    fn poll_search(&mut self) -> bool {
        let Some(keys) = self.search_worker.poll() else {
            return false;
        };
        let positions: std::collections::HashMap<&str, usize> = self
            .sorted_keys
            .iter()
            .enumerate()
            .map(|(index, key)| (key.as_str(), index))
            .collect();
        let indices: Vec<usize> = keys
            .iter()
            .filter(|key| {
                self.pending_search_group
                    .as_ref()
                    .is_none_or(|group| group.contains(*key))
            })
            .filter_map(|key| positions.get(key.as_str()).copied())
            .collect();
        let selection = self
            .pending_search_selection
            .take()
            .and_then(|key| {
                indices
                    .iter()
                    .position(|&index| self.sorted_keys[index] == key)
            })
            .unwrap_or(0);
        self.search_bar_state.result_count = indices.len();
        self.filtered_indices = Some(indices);
        self.search_bar_state.searching = false;
        self.entry_list_state.select(selection);
        true
    }

    // ── Visible entries ──

    /// True only when the field editor is open *for* a citekey template item
    /// (not for export/import path dialogs or other settings).
    pub fn is_editing_citekey_template(&self) -> bool {
        match &self.pending_action {
            Some(PendingAction::EditSetting { setting_id }) => {
                setting_id.starts_with("citekey.template.")
            }
            _ => false,
        }
    }

    #[allow(dead_code)]
    pub fn visible_entries(&self) -> Vec<&Entry> {
        if let Some(ref indices) = self.filtered_indices {
            indices
                .iter()
                .filter_map(|&i| {
                    self.sorted_keys
                        .get(i)
                        .and_then(|k| self.database.entries.get(k))
                })
                .collect()
        } else {
            self.sorted_keys
                .iter()
                .filter_map(|k| self.database.entries.get(k))
                .collect()
        }
    }

    pub fn visible_entry_count(&self) -> usize {
        if let Some(ref indices) = self.filtered_indices {
            indices.len()
        } else {
            self.sorted_keys.len()
        }
    }

    fn selected_entry_key(&self) -> Option<String> {
        let idx = self.entry_list_state.selected();
        if let Some(ref indices) = self.filtered_indices {
            indices
                .get(idx)
                .and_then(|&i| self.sorted_keys.get(i))
                .cloned()
        } else {
            self.sorted_keys.get(idx).cloned()
        }
    }

    // ── Detail view ──

    fn open_detail(&mut self) {
        if self.focus == Focus::Groups && self.show_groups {
            self.select_group();
            return;
        }
        if let Some(key) = self.selected_entry_key() {
            if let Some(entry) = self.database.entries.get(&key) {
                self.detail_state = Some(EntryDetailState::new(
                    entry,
                    self.config.field_groups.clone(),
                ));
                self.detail_entry_key = Some(key);
                self.mode = InputMode::Detail;
            }
        }
    }

    fn close_detail(&mut self) {
        // Flush any pending list refresh while the edited entry is still
        // known, then put the list cursor on it.
        if self.view_dirty {
            self.refresh_view();
        }
        if let Some(key) = self.detail_entry_key.take() {
            self.select_entry_key(&key);
            if self.search_bar_state.searching {
                self.pending_search_selection = Some(key);
            }
        }
        self.detail_state = None;
        self.field_editor_state = None;
        self.mode = InputMode::Normal;
    }

    // ── Entry CRUD ──

    fn start_change_entry_type(&mut self) {
        let Some(entry_key) = self.detail_entry_key.clone() else {
            return;
        };
        let types: Vec<String> = ENTRY_TYPE_CHOICES.iter().map(|s| s.to_string()).collect();
        // Pre-select the entry's current type in the picker
        let current = self
            .database
            .entries
            .get(&entry_key)
            .map(|e| e.entry_type.display_name().to_string());
        let selected = current
            .as_deref()
            .and_then(|name| types.iter().position(|t| t == name))
            .unwrap_or(0);
        let mut dialog = DialogState::type_picker_titled("Change Entry Type", types);
        dialog.select(selected);
        self.dialog_state = Some(dialog);
        self.pending_action = Some(PendingAction::ChangeEntryType { entry_key });
        self.mode = InputMode::Dialog;
    }

    fn start_add_entry(&mut self) {
        let types: Vec<String> = ENTRY_TYPE_CHOICES.iter().map(|s| s.to_string()).collect();
        self.dialog_state = Some(DialogState::type_picker(types));
        self.pending_action = Some(PendingAction::AddEntryType);
        self.mode = InputMode::Dialog;
    }

    fn add_entry_of_type(&mut self, type_name: &str) {
        let entry_type = EntryType::parse(type_name);
        let (required, _) = crate::bib::entry_types::fields_for_type(&entry_type);

        let mut fields = IndexMap::new();
        for field in required {
            fields.insert(field.to_string(), String::new());
        }

        // Never overwrite an existing entry with the same placeholder key.
        let key = self.unique_citekey(&format!("New_{}", type_name), "");
        let entry = Entry {
            entry_type,
            citation_key: key.clone(),
            fields,
            group_memberships: Vec::new(),
            raw_index: usize::MAX,
            dirty: true,
        };

        self.database.entries.insert(key.clone(), entry);
        self.push_undo(UndoItem::EntryAdded {
            entry_key: key.clone(),
        });
        self.refresh_view();

        // Open detail view for the new entry
        self.detail_entry_key = Some(key.clone());
        if let Some(entry) = self.database.entries.get(&key) {
            self.detail_state = Some(EntryDetailState::new(
                entry,
                self.config.field_groups.clone(),
            ));
        }
        self.mode = InputMode::Detail;
        self.pending_dup_check = Some(key);
        self.status_message = Some(format!("Added new {} entry", type_name));
    }

    fn apply_entry_type_change(&mut self, entry_key: &str, type_name: &str) {
        let new_type = EntryType::parse(type_name);
        if let Some(entry) = self.database.entries.get_mut(entry_key) {
            if entry.entry_type == new_type {
                self.mode = InputMode::Detail;
                return;
            }
            let old_type = entry.entry_type.clone();
            self.push_undo(UndoItem::EntryTypeChanged {
                entry_key: entry_key.to_string(),
                old_type,
            });
            let entry = self.database.entries.get_mut(entry_key).unwrap();
            entry.entry_type = new_type;
            entry.dirty = true;
        }
        // Rebuild detail state to reflect new required/optional categorisation
        if self.detail_entry_key.as_deref() == Some(entry_key) {
            if let Some(entry) = self.database.entries.get(entry_key) {
                let snapshot = entry.clone();
                if let Some(ref mut detail) = self.detail_state {
                    detail.refresh(&snapshot);
                }
            }
        }
        self.mode = InputMode::Detail;
        self.status_message = Some(format!("Entry type changed to {}", type_name));
    }

    fn start_delete_entry(&mut self) {
        let Some(key) = self.selected_entry_key() else {
            return;
        };

        let local_files = self.resolve_entry_local_files(&key);
        let owners = self.attachment_owners();
        let shared: Vec<Vec<String>> = local_files
            .iter()
            .map(|path| self.other_attachment_owners(&owners, &key, path))
            .collect();

        if local_files.is_empty() {
            // No local files — simple yes/no confirm (existing behaviour).
            self.dialog_state = Some(DialogState::confirm(
                "Delete Entry",
                &format!("Delete '{}'?", key),
            ));
            self.pending_action = Some(PendingAction::DeleteEntry(key));
        } else if local_files.len() == 1 && shared[0].is_empty() {
            // One unshared local file — TypePicker with three clear choices.
            let file = local_files.into_iter().next().unwrap_or_default();
            let fname = file
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("file")
                .to_string();
            self.dialog_state = Some(DialogState::type_picker_titled(
                &format!("Delete '{}'", key),
                vec![
                    format!(
                        "Delete entry + {} (permanent; undo restores only the entry)",
                        fname
                    ),
                    "Delete entry only".to_string(),
                    "Cancel".to_string(),
                ],
            ));
            self.pending_action = Some(PendingAction::DeleteEntryWithFile {
                entry_key: key,
                file,
            });
        } else {
            // Several files, or any file another entry also uses: a checkbox
            // list. Files used by other entries start unchecked and name
            // those entries, so deleting one is a deliberate choice.
            let labels: Vec<(String, bool)> = local_files
                .iter()
                .zip(&shared)
                .map(|(p, others)| {
                    let name = p
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("?")
                        .to_string();
                    if others.is_empty() {
                        (name, true)
                    } else {
                        (
                            format!("{} (also used by {})", name, describe_owners(others)),
                            false,
                        )
                    }
                })
                .collect();
            self.dialog_state = Some(DialogState::file_delete_select(
                &format!("Delete '{}' — checked files are deleted permanently", key),
                labels,
            ));
            self.pending_action = Some(PendingAction::DeleteEntryWithFileSelect {
                entry_key: key,
                files: local_files,
            });
        }
        self.mode = InputMode::Dialog;
    }

    /// Delete an entry and the given attachment files, then report the
    /// outcome. File deletion is permanent and outside undo; a file that
    /// cannot be deleted is named in the status line.
    fn delete_entry_and_files(&mut self, key: &str, files: &[std::path::PathBuf]) {
        let mut deleted = 0usize;
        let mut failures = Vec::new();
        for path in files {
            match std::fs::remove_file(path) {
                Ok(()) => deleted += 1,
                Err(e) => failures.push(format!("{}: {}", path.display(), e)),
            }
        }
        self.delete_entry(key);
        let mut message = format!("Deleted '{}'", key);
        if deleted > 0 {
            message.push_str(&format!(
                " and {} file{} (file deletion cannot be undone)",
                deleted,
                if deleted == 1 { "" } else { "s" }
            ));
        }
        if !failures.is_empty() {
            message.push_str(&format!("; could not delete {}", failures.join("; ")));
        }
        self.status_message = Some(message);
    }

    /// Collect paths of locally-existing files referenced in the entry's `file` field.
    fn resolve_entry_local_files(&self, key: &str) -> Vec<std::path::PathBuf> {
        use crate::util::open::{effective_file_dir, parse_file_field, resolve_file_path};
        let entry = match self.database.entries.get(key) {
            Some(e) => e,
            None => return vec![],
        };
        let file_value = match entry.fields.get("file") {
            Some(v) if !v.trim().is_empty() => v.clone(),
            _ => return vec![],
        };
        let bib_dir = effective_file_dir(
            &self.bib_path,
            self.database.jabref_meta.file_directory.as_deref(),
        );
        parse_file_field(&file_value)
            .into_iter()
            .map(|f| resolve_file_path(&f.path, &bib_dir))
            .filter(|p| p.exists())
            .collect()
    }

    fn delete_entry(&mut self, key: &str) {
        if let Some(entry) = self.database.entries.get(key).cloned() {
            self.push_undo(UndoItem::EntryDeleted {
                entry: entry.clone(),
            });
            if entry.raw_index != usize::MAX {
                self.deleted_raw_indices.push(entry.raw_index);
            }
        }
        self.database.entries.shift_remove(key);
        self.refresh_view();

        let count = self.visible_entry_count();
        if self.entry_list_state.selected() >= count && count > 0 {
            self.entry_list_state.select(count - 1);
        }
        self.status_message = Some(format!("Deleted '{}'", key));
    }

    fn duplicate_entry(&mut self) {
        if let Some(key) = self.selected_entry_key() {
            if let Some(entry) = self.database.entries.get(&key).cloned() {
                // Never overwrite an existing entry (e.g. duplicating twice).
                let new_key = self.unique_citekey(&format!("{}_copy", key), "");
                // Remember how the values are written, to keep `@String` names.
                if let Some(RawItem::Entry(raw)) = self.database.raw_file.items.get(entry.raw_index)
                {
                    self.duplicated_raw.push(raw.clone());
                }
                let mut new_entry = entry;
                new_entry.citation_key = new_key.clone();
                new_entry.dirty = true;
                // The copy must get its own raw slot on save — keeping the
                // original's raw_index would overwrite the original on disk.
                new_entry.raw_index = usize::MAX;
                self.database.entries.insert(new_key.clone(), new_entry);
                self.push_undo(UndoItem::EntryAdded { entry_key: new_key });
                self.refresh_view();
                self.status_message = Some("Entry duplicated".to_string());
            }
        }
    }

    fn action_entry_key(&self) -> Option<String> {
        self.detail_entry_key
            .clone()
            .or_else(|| self.selected_entry_key())
    }

    fn open_file(&mut self) {
        use crate::util::open::{effective_file_dir, parse_file_field, resolve_file_path};

        let key = match self.action_entry_key() {
            Some(k) => k,
            None => return,
        };
        let file_value = match self
            .database
            .entries
            .get(&key)
            .and_then(|e| e.fields.get("file"))
            .cloned()
        {
            Some(v) if !v.trim().is_empty() => v,
            _ => {
                self.status_message = Some("No file attached to this entry".to_string());
                return;
            }
        };

        let files = parse_file_field(&file_value);
        if files.is_empty() {
            self.status_message = Some("No file attached to this entry".to_string());
            return;
        }

        // If in detail mode with a specific FileEntry row selected, open that file directly.
        let selected_idx = self
            .detail_state
            .as_ref()
            .and_then(|d| d.selected_file_index());

        let bib_dir = effective_file_dir(
            &self.bib_path,
            self.database.jabref_meta.file_directory.as_deref(),
        );

        if let Some(idx) = selected_idx {
            if let Some(f) = files.get(idx) {
                let path = resolve_file_path(&f.path, &bib_dir);
                match self.opener.open_path(&path) {
                    Ok(()) => self.status_message = Some(format!("Opening {}", path.display())),
                    Err(e) => self.status_message = Some(format!("Error: {}", e)),
                }
                return;
            }
        }

        if files.len() == 1 {
            let path = resolve_file_path(&files[0].path, &bib_dir);
            match self.opener.open_path(&path) {
                Ok(()) => self.status_message = Some(format!("Opening {}", path.display())),
                Err(e) => self.status_message = Some(format!("Error: {}", e)),
            }
        } else {
            let options: Vec<String> = files.iter().map(|f| f.label()).collect();
            self.dialog_state = Some(DialogState::type_picker_titled("Open File", options));
            self.pending_action = Some(PendingAction::OpenFile(files));
            self.mode = InputMode::Dialog;
        }
    }

    fn open_web(&mut self) {
        use crate::util::open::doi_to_url;

        let key = match self.action_entry_key() {
            Some(k) => k,
            None => return,
        };
        let entry = match self.database.entries.get(&key) {
            Some(e) => e,
            None => return,
        };

        let doi_url = entry
            .fields
            .get("doi")
            .filter(|v| !v.trim().is_empty())
            .map(|v| doi_to_url(v.trim()));
        let raw_url = entry
            .fields
            .get("url")
            .filter(|v| !v.trim().is_empty())
            .map(|v| v.trim().to_string());

        let isbn_url = entry
            .fields
            .get("isbn")
            .filter(|v| !v.trim().is_empty())
            .map(|v| {
                // Strip spaces and hyphens to get a clean ISBN for the URL
                let clean: String = v.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
                format!("https://openlibrary.org/search?isbn={}", clean)
            });

        let mut urls: Vec<(String, String)> = Vec::new(); // (label, url)
        if let Some(u) = doi_url {
            urls.push((format!("DOI: {}", u), u));
        }
        if let Some(u) = raw_url {
            urls.push((format!("URL: {}", u), u.clone()));
        }
        if let Some(u) = isbn_url {
            urls.push(("ISBN (openlibrary.org)".to_string(), u));
        }

        match urls.len() {
            0 => {
                // No DOI/URL/ISBN — fetch one from metadata instead
                self.start_fetch_doi();
            }
            1 => {
                let url = urls.remove(0).1;
                match self.opener.open_url(&url) {
                    Ok(()) => self.status_message = Some(format!("Opening {}", url)),
                    Err(e) => self.status_message = Some(format!("Error: {}", e)),
                }
            }
            _ => {
                let labels: Vec<String> = urls.iter().map(|(l, _)| l.clone()).collect();
                let raw_urls: Vec<String> = urls.into_iter().map(|(_, u)| u).collect();
                self.dialog_state = Some(DialogState::type_picker_titled("Open Web Link", labels));
                self.pending_action = Some(PendingAction::OpenWeb(raw_urls));
                self.mode = InputMode::Dialog;
            }
        }
    }

    fn yank_citekey(&mut self) {
        let key = match self.selected_entry_key() {
            Some(k) => k,
            None => return,
        };
        let yank_format = self.config.general.yank_format.clone();
        match yank_format.as_str() {
            "prompt" => {
                let style = self.config.citation.style.clone();
                let choices = self.yank_usage.ordered_choices();
                self.dialog_state = Some(DialogState::type_picker_with_hotkeys(
                    "Yank to clipboard",
                    choices.iter().map(|c| c.label(&style)).collect(),
                    choices.iter().map(|c| c.hotkey()).collect(),
                ));
                self.pending_action = Some(PendingAction::YankPrompt {
                    entry_key: key,
                    choices,
                });
                self.mode = InputMode::Dialog;
            }
            format => {
                self.do_yank(&key, format);
            }
        }
    }

    /// Run a choice picked from the `yy` prompt and count it toward the
    /// picker's most-used-first ordering.
    fn yank_from_prompt(&mut self, entry_key: &str, choice: YankChoice) {
        self.yank_usage.record(choice);
        if let Some(path) = &self.usage_path {
            // Losing a usage count is harmless; never let it mask the yank.
            let _ = self.yank_usage.save(path);
        }
        self.do_yank(entry_key, choice.format_id());
    }

    /// Copy `entry_key` to clipboard in the given format string.
    fn do_yank(&mut self, entry_key: &str, format: &str) {
        if format == "file" {
            self.yank_files(entry_key);
            return;
        }
        let entry = match self.database.entries.get(entry_key) {
            Some(e) => e,
            None => return,
        };
        let (text, label) = match format {
            "citation_key" => (
                entry.citation_key.clone(),
                format!("key '{}'", entry.citation_key),
            ),
            "bibtex" => (
                serialize_entry(
                    entry,
                    self.config.save.align_fields,
                    self.config.save.field_order == "alphabetical",
                    None,
                ),
                format!("BibTeX entry for '{}'", entry.citation_key),
            ),
            _ => (
                format_citation_with(
                    entry,
                    &self.config.citation.style,
                    &self.config.save.journal_abbreviations,
                ),
                format!("citation for '{}'", entry.citation_key),
            ),
        };
        match self.clipboard.copy(&text) {
            Ok(()) => self.status_message = Some(format!("Copied {} to clipboard", label)),
            Err(e) => self.status_message = Some(format!("Clipboard error: {}", e)),
        }
    }

    /// Put every existing file attached to `entry_key` on the clipboard so
    /// it can be pasted as an attachment (e.g. into an email).
    fn yank_files(&mut self, entry_key: &str) {
        use crate::util::open::{effective_file_dir, parse_file_field, resolve_file_path};

        let files = self
            .database
            .entries
            .get(entry_key)
            .and_then(|e| e.fields.get("file"))
            .map(|v| parse_file_field(v))
            .unwrap_or_default();
        if files.is_empty() {
            self.status_message = Some("No file attached to this entry".to_string());
            return;
        }
        let bib_dir = effective_file_dir(
            &self.bib_path,
            self.database.jabref_meta.file_directory.as_deref(),
        );
        let (found, missing): (Vec<PathBuf>, Vec<PathBuf>) = files
            .iter()
            .map(|f| resolve_file_path(&f.path, &bib_dir))
            .partition(|p| p.exists());
        if found.is_empty() {
            self.status_message =
                Some(format!("Attached file not found: {}", missing[0].display()));
            return;
        }
        let what = if found.len() == 1 {
            format!(
                "file '{}'",
                found[0].file_name().unwrap_or_default().to_string_lossy()
            )
        } else {
            format!("{} files", found.len())
        };
        self.status_message = Some(match self.clipboard.copy_files(&found) {
            Ok(()) if missing.is_empty() => format!("Copied {} to clipboard", what),
            Ok(()) => format!("Copied {} to clipboard ({} missing)", what, missing.len()),
            Err(e) => format!("Clipboard error: {}", e),
        });
    }

    // ── Citation preview ──

    fn show_citation_preview(&mut self) {
        let key = match self.selected_entry_key() {
            Some(k) => k,
            None => return,
        };
        let citation = match self.database.entries.get(&key) {
            Some(entry) => format_citation_with(
                entry,
                &self.config.citation.style,
                &self.config.save.journal_abbreviations,
            ),
            None => return,
        };
        self.citation_preview_state = Some(CitationPreviewState {
            citation,
            entry_key: key,
            style_name: self.config.citation.style.clone(),
        });
        self.mode = InputMode::CitationPreview;
    }

    // ── Commands ──

    /// How field values are shown right now (the `B` and `L` toggles and the
    /// display config).
    pub fn display_options(&self) -> crate::tui::components::display::DisplayOptions {
        crate::tui::components::display::DisplayOptions {
            show_braces: self.show_braces,
            render_latex: self.render_latex,
            abbreviate_authors: self.config.display.abbreviate_authors,
            // The journal column always shows the abbreviated form.
            abbreviate_journal: true,
        }
    }

    /// `:warnings`: the problems found when the file was read, which the
    /// startup status line only summarizes.
    fn show_warnings(&mut self) {
        let skipped = &self.database.raw_file.warnings;
        let values = &self.database.value_warnings;
        if skipped.is_empty() && values.is_empty() {
            self.status_message = Some("No warnings: every item in the file was read".to_string());
            return;
        }
        let mut warnings: Vec<&crate::bib::model::ParseWarning> =
            skipped.iter().chain(values).collect();
        warnings.sort_by_key(|w| w.line);
        let mut message: String = warnings
            .iter()
            .map(|w| format!("Line {}: {}\n", w.line, w.message))
            .collect();
        if !skipped.is_empty() {
            message.push_str(
                "\nSkipped items' text is kept unchanged in the file; fix them in an editor to load them.",
            );
        }
        self.dialog_state = Some(DialogState::message(
            &format!("{} warning(s) reading the file (yy: copy)", warnings.len()),
            &message,
        ));
        self.pending_action = Some(PendingAction::DismissMessage);
        self.mode = InputMode::Dialog;
    }

    fn execute_command(&mut self) {
        let cmd = self.command_palette_state.input.trim().to_string();
        self.mode = InputMode::Normal;

        match cmd.as_str() {
            "w" | "write" | "save" => self.request_save(false),
            "w!" | "write!" => self.request_save_with(false, true),
            "q" | "quit" => {
                if self.dirty {
                    self.dialog_state = Some(DialogState::confirm(
                        "Quit",
                        "Unsaved changes. Quit without saving?",
                    ));
                    self.pending_action = Some(PendingAction::Quit);
                    self.mode = InputMode::Dialog;
                } else {
                    self.should_quit = true;
                }
            }
            "q!" => {
                self.should_quit = true;
            }
            "wq" => {
                self.request_save(true);
            }
            "wq!" => {
                self.request_save_with(true, true);
            }
            "dups" | "duplicates" => self.open_duplicate_review(),
            "warnings" => self.show_warnings(),
            "settings-export bib" => self.request_library_export(),
            "settings-clear-bib" => self.clear_library_settings(),
            _ if cmd == "settings-export yaml" || cmd.starts_with("settings-export yaml ") => {
                let path = cmd["settings-export yaml".len()..].trim();
                if path.is_empty() {
                    self.field_editor_state =
                        Some(FieldEditorState::for_path("Export path", "bibtui.yaml"));
                    self.path_completions.clear();
                    self.pending_action = Some(PendingAction::ExportSettings);
                    self.mode = InputMode::Editing;
                } else {
                    self.export_settings(path);
                }
            }
            _ if cmd.starts_with("settings-export") => {
                self.status_message =
                    Some("Usage: :settings-export bib | :settings-export yaml [path]".into());
            }
            _ if cmd.starts_with("sort ") || cmd == "sort" => {
                let field = cmd.trim_start_matches("sort").trim().to_string();
                let msg = if field == "none" {
                    self.sort.field = "none".to_string();
                    "Sort cleared (file order)".to_string()
                } else if field.is_empty() {
                    // Toggle ascending/descending on current sort field
                    self.sort.ascending = !self.sort.ascending;
                    let dir = if self.sort.ascending { "↑" } else { "↓" };
                    format!("Sorted by {} {}", self.sort.field, dir)
                } else if self.sort.field == field {
                    // Same field: toggle direction
                    self.sort.ascending = !self.sort.ascending;
                    let dir = if self.sort.ascending { "↑" } else { "↓" };
                    format!("Sorted by {} {}", self.sort.field, dir)
                } else {
                    self.sort.field = field.clone();
                    self.sort.ascending = true;
                    let dir = if self.sort.ascending { "↑" } else { "↓" };
                    format!("Sorted by {} {}", self.sort.field, dir)
                };
                self.refresh_view();
                self.status_message = Some(msg);
            }
            _ if cmd.starts_with("import ") => {
                let doi_or_url = cmd["import ".len()..].trim().to_string();
                if !doi_or_url.is_empty() {
                    self.spawn_import(doi_or_url);
                }
            }
            _ if cmd.starts_with("export-json") => {
                let path = cmd["export-json".len()..].trim().to_string();
                if path.is_empty() {
                    self.handle_action(Action::ExportJson);
                } else {
                    self.do_export_json(&path);
                }
            }
            _ if cmd.starts_with("export-ris") => {
                let path = cmd["export-ris".len()..].trim().to_string();
                if path.is_empty() {
                    self.handle_action(Action::ExportRis);
                } else {
                    self.do_export_ris(&path);
                }
            }
            _ if cmd.starts_with("group ") => {
                let group_name = cmd["group ".len()..].trim().to_string();
                if !group_name.is_empty() {
                    self.apply_group_filter(&group_name);
                }
            }
            _ if cmd.starts_with("search ") => {
                let query = cmd["search ".len()..].trim().to_string();
                if !query.is_empty() {
                    self.search_bar_state.query = query.clone();
                    self.update_search();
                    self.status_message = Some(format!("Search: {}", query));
                }
            }
            _ => {
                self.status_message = Some(format!("Unknown command: {}", cmd));
            }
        }
    }

    // ── Dialog handling ──

    fn handle_dialog_confirm(&mut self) {
        let action = self.pending_action.take();
        let dialog = self.dialog_state.take();
        self.mode = InputMode::Normal;

        match action {
            Some(PendingAction::DeleteEntry(key)) => {
                self.delete_entry(&key);
            }
            Some(PendingAction::OverwriteExport { kind, path }) => {
                if kind == ExportKind::Settings && self.settings_state.is_some() {
                    self.mode = InputMode::Settings;
                }
                self.write_export(kind, &path, true);
            }
            Some(PendingAction::ApplyLibrarySettings { changes }) => {
                if self.settings_state.is_some() {
                    self.mode = InputMode::Settings;
                }
                self.confirm_library_changes(changes);
            }
            Some(PendingAction::DeleteEntryWithFile { entry_key, file }) => {
                let selected = dialog.as_ref().map(|d| d.selected()).unwrap_or(2);
                match selected {
                    0 => {
                        // Delete entry and the one attached file.
                        self.delete_entry_and_files(&entry_key, &[file]);
                    }
                    1 => {
                        // Delete entry, keep file.
                        self.delete_entry(&entry_key);
                    }
                    _ => {
                        // Cancel — do nothing; mode already reset to Normal above.
                    }
                }
            }
            Some(PendingAction::DeleteEntryWithFileSelect { entry_key, files }) => {
                // Delete the entry unconditionally; delete only the checked files.
                let mut checked = Vec::new();
                if let Some(ref d) = dialog {
                    if let DialogKind::FileDeleteSelect {
                        files: ref labels, ..
                    } = d.kind
                    {
                        for (path, (_, delete)) in files.iter().zip(labels.iter()) {
                            if *delete {
                                checked.push(path.clone());
                            }
                        }
                    }
                }
                self.delete_entry_and_files(&entry_key, &checked);
            }
            Some(PendingAction::AddEntryType) => {
                if let Some(dialog) = dialog {
                    if let DialogKind::TypePicker { options, .. } = &dialog.kind {
                        let selected = dialog.selected();
                        if let Some(type_name) = options.get(selected) {
                            self.add_entry_of_type(&type_name.clone());
                        }
                    }
                }
            }
            Some(PendingAction::ChangeEntryType { entry_key }) => {
                if let Some(dialog) = dialog {
                    if let DialogKind::TypePicker { options, .. } = &dialog.kind {
                        let selected = dialog.selected();
                        if let Some(type_name) = options.get(selected).cloned() {
                            self.apply_entry_type_change(&entry_key, &type_name);
                        }
                    }
                }
            }
            Some(PendingAction::OpenFile(files)) => {
                self.return_to_open_view();
                if let Some(dialog) = dialog {
                    let selected = dialog.selected();
                    if let Some(file) = files.get(selected) {
                        let bib_dir = crate::util::open::effective_file_dir(
                            &self.bib_path,
                            self.database.jabref_meta.file_directory.as_deref(),
                        );
                        let path = crate::util::open::resolve_file_path(&file.path, &bib_dir);
                        match self.opener.open_path(&path) {
                            Ok(()) => {
                                self.status_message = Some(format!("Opening {}", path.display()))
                            }
                            Err(e) => self.status_message = Some(format!("Error: {}", e)),
                        }
                    }
                }
            }
            Some(PendingAction::ChooseDoi { lookup, candidates }) => {
                let selected = dialog.as_ref().map(|d| d.selected()).unwrap_or(usize::MAX);
                self.return_to_open_view();
                self.choose_doi_candidate(lookup, candidates, selected);
            }
            Some(PendingAction::OpenWeb(urls)) => {
                self.return_to_open_view();
                if let Some(dialog) = dialog {
                    let selected = dialog.selected();
                    if let Some(url) = urls.get(selected) {
                        let url = url.clone();
                        match self.opener.open_url(&url) {
                            Ok(()) => self.status_message = Some(format!("Opening {}", url)),
                            Err(e) => self.status_message = Some(format!("Error: {}", e)),
                        }
                    }
                }
            }
            Some(PendingAction::DeleteGroup { path }) => {
                self.finish_delete_group(path);
            }
            Some(PendingAction::StripGroupMembership { group_name }) => {
                self.strip_group_membership(&group_name);
            }
            Some(PendingAction::AssignGroups { entry_key }) => {
                if let Some(dialog) = dialog {
                    if let DialogKind::GroupAssign { groups } = &dialog.kind {
                        let selected: Vec<String> = groups
                            .iter()
                            .filter(|(_, checked)| *checked)
                            .map(|(name, _)| name.clone())
                            .collect();
                        self.finish_assign_groups(&entry_key.clone(), selected);
                    }
                }
                self.mode = InputMode::Detail;
            }
            Some(PendingAction::YankPrompt { entry_key, choices }) => {
                let idx = dialog.as_ref().map(|d| d.selected()).unwrap_or(0);
                if let Some(&choice) = choices.get(idx) {
                    self.yank_from_prompt(&entry_key, choice);
                }
            }
            Some(PendingAction::Save) => {
                self.save();
            }
            Some(PendingAction::SaveAndQuit) => {
                self.should_quit = self.save();
            }
            Some(PendingAction::Quit) => {
                // Quit-confirm dialog: quit without saving.
                self.should_quit = true;
            }
            Some(PendingAction::SyncFilenamesOnly) => {
                self.sync_filenames(true);
            }
            Some(PendingAction::DismissMessage) => {
                // Message popup dismissed — nothing to do; mode already reset above.
            }
            Some(PendingAction::DismissMergeReport) => {
                if self.dedup_review_state.is_some() {
                    self.mode = InputMode::DedupReview;
                }
            }
            Some(PendingAction::ImportDuplicate {
                new_key,
                existing,
                reasons,
            }) => {
                let choice = dialog.as_ref().map(|d| d.selected()).unwrap_or(1);
                self.resolve_import_duplicate(choice, new_key, existing, reasons);
            }
            Some(PendingAction::AddGroup { .. })
            | Some(PendingAction::RenameGroup { .. })
            | Some(PendingAction::EditSetting { .. })
            | Some(PendingAction::ExportSettings)
            | Some(PendingAction::ImportSettings)
            | Some(PendingAction::AddFieldGroup)
            | Some(PendingAction::EditFieldGroupFields { .. })
            | Some(PendingAction::RenameFieldGroup { .. })
            | Some(PendingAction::AddColumn)
            | Some(PendingAction::EditColumnWidth { .. })
            | Some(PendingAction::RenameColumn { .. })
            | Some(PendingAction::NewFile)
            | Some(PendingAction::ImportUrl)
            | Some(PendingAction::AddFileAttachment { .. })
            | Some(PendingAction::EditFileAttachment { .. })
            | Some(PendingAction::ExportJson)
            | Some(PendingAction::ExportRis) => {
                // These are confirmed through confirm_edit(), not this path
            }
            None => {
                // No pending action — just close the dialog (mode was already
                // reset above). Quitting requires an explicit
                // PendingAction::Quit so a stray confirm can never exit the app.
            }
        }
    }

    /// Leave a dialog for the view it was opened from: the detail view if it is
    /// still open, otherwise the entry list.
    fn return_to_open_view(&mut self) {
        self.mode = if self.detail_state.is_some() {
            InputMode::Detail
        } else {
            InputMode::Normal
        };
    }

    // ── Settings import / export ──

    /// Export the YAML layer. Settings stored in the library are not
    /// included, so a library's overrides never leak into a global config.
    fn export_settings(&mut self, path: &str) {
        self.start_export(ExportKind::Settings, path);
    }

    fn do_export_json(&mut self, path: &str) {
        self.start_export(ExportKind::Json, path);
    }

    fn do_export_ris(&mut self, path: &str) {
        self.start_export(ExportKind::Ris, path);
    }

    /// True when `path` is (or aliases, via a symlink or hard link) the open
    /// bibliography, including a not-yet-created new bibliography's path.
    fn is_open_bibliography(&self, path: &std::path::Path) -> bool {
        if crate::util::persistence::same_file(path, &self.bib_path) {
            return true;
        }
        // Neither file need exist yet: compare the resolved locations.
        let resolve = |p: &std::path::Path| -> Option<std::path::PathBuf> {
            if let Ok(canonical) = std::fs::canonicalize(p) {
                return Some(canonical);
            }
            let name = p.file_name()?;
            let parent = p.parent().filter(|d| !d.as_os_str().is_empty());
            let parent = std::fs::canonicalize(parent.unwrap_or(std::path::Path::new("."))).ok()?;
            Some(parent.join(name))
        };
        matches!((resolve(path), resolve(&self.bib_path)), (Some(a), Some(b)) if a == b)
    }

    /// Validate an export destination, asking before replacing an existing
    /// file. The open bibliography is never an acceptable destination.
    fn start_export(&mut self, kind: ExportKind, path: &str) {
        let path = std::path::PathBuf::from(expand_tilde(path));
        if self.is_open_bibliography(&path) {
            self.status_message = Some(format!(
                "Export refused: {} is the open bibliography",
                path.display()
            ));
            return;
        }
        if std::fs::symlink_metadata(&path).is_ok() {
            self.dialog_state = Some(DialogState::confirm(
                "Overwrite File",
                &format!("{} exists. Replace it?", path.display()),
            ));
            self.pending_action = Some(PendingAction::OverwriteExport { kind, path });
            self.mode = InputMode::Dialog;
            return;
        }
        self.write_export(kind, &path, false);
    }

    /// Serialize and write an export. With `replace`, an existing file is
    /// replaced atomically; otherwise the write fails if a file appeared at
    /// `path` since the destination was checked. Either way a failed write
    /// leaves any previous file intact.
    fn write_export(&mut self, kind: ExportKind, path: &std::path::Path, replace: bool) {
        // Re-check at write time: the destination may have changed since the
        // prompt (e.g. replaced by a link to the bibliography).
        if self.is_open_bibliography(path) {
            self.status_message = Some(format!(
                "Export refused: {} is the open bibliography",
                path.display()
            ));
            return;
        }
        let contents = match kind {
            ExportKind::Settings => serde_yaml::to_string(&self.base_config)
                .map_err(|e| format!("Serialise failed: {}", e)),
            ExportKind::Json => export_csl_json(&self.database)
                .map_err(|e| format!("CSL-JSON serialisation failed: {}", e)),
            ExportKind::Ris => Ok(export_ris(&self.database)),
        };
        let contents = match contents {
            Ok(contents) => contents,
            Err(message) => {
                self.status_message = Some(message);
                return;
            }
        };
        let result = if replace {
            self.save_io.persist(path, contents.as_bytes())
        } else {
            self.save_io.persist_new(path, contents.as_bytes())
        };
        let path = path.display();
        self.status_message = Some(match result {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                format!(
                    "Export failed: {} was created meanwhile; not replaced",
                    path
                )
            }
            Err(e) => format!("Export failed: {}", e),
            Ok(()) => match kind {
                ExportKind::Settings => {
                    let note = if self.library.overrides().is_empty() {
                        ""
                    } else {
                        " (library settings not included; B writes them to the .bib)"
                    };
                    format!("Settings exported to {}{}", path, note)
                }
                ExportKind::Json => format!(
                    "Exported {} entries as CSL-JSON to {}",
                    self.database.entries.len(),
                    path
                ),
                ExportKind::Ris => format!(
                    "Exported {} entries as RIS to {}",
                    self.database.entries.len(),
                    path
                ),
            },
        });
    }

    /// Sync all runtime fields that shadow config values, and rebuild the theme.
    /// Call this whenever the config is mutated (settings toggle, edit, or import).
    fn sync_runtime_from_config(&mut self) {
        self.render_latex = self.config.display.render_latex;
        self.show_braces = self.config.display.show_braces;
        self.show_groups = self.config.display.show_groups;
        self.theme = Theme::from_config(&self.config.theme);
        // If the detail view is open, rebuild display items with current field groups.
        if let Some(key) = self.detail_entry_key.clone() {
            if let Some(entry) = self.database.entries.get(&key) {
                let entry_clone = entry.clone();
                let groups = self.config.field_groups.clone();
                if let Some(ref mut detail) = self.detail_state {
                    detail.refresh_with_groups(&entry_clone, groups);
                }
            }
        }
    }

    fn import_settings(&mut self, path: &str) {
        match std::fs::read_to_string(expand_tilde(path)) {
            Ok(contents) => {
                match serde_yaml::from_str::<crate::config::schema::Config>(&contents) {
                    Ok(mut cfg) => {
                        crate::config::defaults::normalize_citekey_templates(&mut cfg);
                        // Imported YAML replaces the YAML layer; library
                        // settings still take precedence.
                        self.base_config = cfg;
                        let warnings = self.recompute_config();
                        let mut message = format!("Settings imported from {}", path);
                        let color_warnings = self.config.theme.invalid_color_warnings();
                        if !color_warnings.is_empty() {
                            message.push_str(&format!(
                                " | Config warning: {}",
                                color_warnings.join("; ")
                            ));
                        }
                        if !warnings.is_empty() {
                            message
                                .push_str(&format!(" | Library settings: {}", warnings.join("; ")));
                        }
                        self.status_message = Some(message);
                    }
                    Err(e) => {
                        self.status_message = Some(format!("Parse failed: {}", e));
                    }
                }
            }
            Err(e) => {
                self.status_message = Some(format!("Read failed: {}", e));
            }
        }
    }

    // ── Undo ──

    fn push_undo(&mut self, item: UndoItem) {
        // A new edit after undo abandons the saved branch; an equal future
        // stack depth must never be mistaken for the same document.
        if self
            .save_generation
            .is_some_and(|saved| saved > self.undo_stack.len())
        {
            self.save_generation = None;
        }
        if self.undo_stack.len() >= MAX_UNDO {
            self.undo_stack.remove(0);
            // Shift the save-generation marker; if it was already at 0 the
            // save point has been evicted and can never be reached again.
            self.save_generation = self.save_generation.and_then(|g| g.checked_sub(1));
        }
        self.view_dirty = true;
        self.undo_stack.push(item);
        self.dirty = self.save_generation != Some(self.undo_stack.len());
    }

    fn undo(&mut self) {
        let Some(item) = self.undo_stack.pop() else {
            self.status_message = Some("Nothing to undo".to_string());
            return;
        };

        let count = match &item {
            UndoItem::Batch(items) => items.len(),
            _ => 1,
        };
        let succeeded = self.undo_apply(item);
        self.refresh_view();
        if !succeeded {
            self.save_generation = None;
        } else if count > 1 {
            self.status_message = Some(format!("Undo: {} changes reverted", count));
        }

        // Recompute dirty from the save-generation marker now that the stack shrank.
        self.dirty = self.save_generation != Some(self.undo_stack.len());

        // If we've returned to the exact saved state, clear per-entry dirty flags
        // too so the entry-list indicator disappears. A duplicate key repaired
        // while loading is not in the file yet and still has to be written.
        if !self.dirty {
            let items = &self.database.raw_file.items;
            for entry in self.database.entries.values_mut() {
                entry.dirty = matches!(
                    items.get(entry.raw_index),
                    Some(RawItem::Entry(raw)) if raw.citation_key != entry.citation_key
                );
            }
        }
    }

    /// Apply a single undo item's revert without touching the undo stack or the
    /// dirty/save-generation bookkeeping.  `undo` handles the stack pop, batch
    /// expansion, and the final dirty recompute.
    fn undo_apply(&mut self, item: UndoItem) -> bool {
        match item {
            UndoItem::Batch(items) => {
                // Nested batches: revert each contained item in reverse order.
                let mut errors = Vec::new();
                for it in items.into_iter().rev() {
                    if !self.undo_apply(it) {
                        errors.push(
                            self.status_message
                                .clone()
                                .unwrap_or_else(|| "Undo failed".into()),
                        );
                    }
                }
                if !errors.is_empty() {
                    self.status_message = Some(errors.join("; "));
                    return false;
                }
                return true;
            }
            UndoItem::FieldChanged {
                entry_key,
                field_name,
                old_value,
            } => {
                if let Some(entry) = self.database.entries.get_mut(&entry_key) {
                    match old_value {
                        Some(v) => {
                            entry.fields.insert(field_name.clone(), v);
                        }
                        None => {
                            entry.fields.shift_remove(&field_name);
                        }
                    }
                    entry.dirty = true;
                    if self.detail_entry_key.as_deref() == Some(entry_key.as_str()) {
                        let snapshot = entry.clone();
                        if let Some(ref mut detail) = self.detail_state {
                            detail.refresh(&snapshot);
                        }
                    }
                }
                self.status_message = Some(format!("Undo: field '{}'", field_name));
            }
            UndoItem::EntryDeleted { mut entry } => {
                let key = entry.citation_key.clone();
                // A save may have removed/reordered this entry's historical slot.
                // Bind to the current raw document, never to the undo snapshot's index.
                let occupied: std::collections::HashSet<_> = self
                    .database
                    .entries
                    .values()
                    .map(|entry| entry.raw_index)
                    .collect();
                entry.raw_index = self
                    .database
                    .raw_file
                    .items
                    .iter()
                    .enumerate()
                    .find_map(|(index, item)| {
                        (matches!(item, RawItem::Entry(raw) if raw.citation_key == key)
                            && !occupied.contains(&index))
                        .then_some(index)
                    })
                    .unwrap_or(usize::MAX);
                if let Some(pos) = self
                    .deleted_raw_indices
                    .iter()
                    .position(|&i| i == entry.raw_index)
                {
                    self.deleted_raw_indices.remove(pos);
                }
                entry.dirty = true;
                self.database.entries.insert(key.clone(), entry);
                self.status_message = Some(format!("Undo: restored '{}'", key));
            }
            UndoItem::EntryAdded { entry_key } => {
                if let Some(entry) = self.database.entries.get(&entry_key) {
                    if entry.raw_index != usize::MAX {
                        self.deleted_raw_indices.push(entry.raw_index);
                    }
                }
                self.database.entries.shift_remove(&entry_key);
                if self.detail_entry_key.as_deref() == Some(entry_key.as_str()) {
                    self.close_detail();
                }
                self.status_message = Some(format!("Undo: removed '{}'", entry_key));
            }
            UndoItem::EntryTypeChanged {
                entry_key,
                old_type,
            } => {
                let old_name = old_type.display_name().to_string();
                if let Some(entry) = self.database.entries.get_mut(&entry_key) {
                    entry.entry_type = old_type;
                    entry.dirty = true;
                    if self.detail_entry_key.as_deref() == Some(entry_key.as_str()) {
                        let snapshot = entry.clone();
                        if let Some(ref mut detail) = self.detail_state {
                            detail.refresh(&snapshot);
                        }
                    }
                }
                self.status_message = Some(format!("Undo: type reverted to {}", old_name));
            }
            UndoItem::CitekeyChanged {
                old_key,
                new_key,
                entry_snapshot,
                original_index,
            } => {
                let current = self.database.entries.shift_remove(&new_key);
                let mut entry = entry_snapshot;
                entry.raw_index = current.map(|e| e.raw_index).unwrap_or(usize::MAX);
                entry.dirty = true;
                entry.citation_key = old_key.clone();
                let position = original_index.min(self.database.entries.len());
                self.database
                    .entries
                    .shift_insert(position, old_key.clone(), entry);
                if self.detail_entry_key.as_deref() == Some(new_key.as_str()) {
                    self.detail_entry_key = Some(old_key.clone());
                    if let Some(e) = self.database.entries.get(&old_key) {
                        let snapshot = e.clone();
                        if let Some(ref mut detail) = self.detail_state {
                            detail.refresh(&snapshot);
                        }
                    }
                }
                self.status_message = Some(format!("Undo: key reverted to '{}'", old_key));
            }
            UndoItem::GroupTreeChanged {
                old_tree,
                active_path,
            } => {
                self.group_tree_state.active_path = active_path;
                self.database.groups = old_tree;
                self.sync_groups_to_raw();
                self.group_tree_state.refresh(&self.database.groups);
                self.status_message = Some("Undo: group change".to_string());
            }
            UndoItem::GroupMembershipChanged {
                entry_key,
                old_memberships,
                old_groups_field,
            } => {
                if let Some(entry) = self.database.entries.get_mut(&entry_key) {
                    entry.group_memberships = old_memberships;
                    match old_groups_field {
                        Some(v) => {
                            entry.fields.insert("groups".to_string(), v);
                        }
                        None => {
                            entry.fields.shift_remove("groups");
                        }
                    }
                    entry.dirty = true;
                    if self.detail_entry_key.as_deref() == Some(entry_key.as_str()) {
                        let snapshot = entry.clone();
                        if let Some(ref mut detail) = self.detail_state {
                            detail.refresh(&snapshot);
                        }
                    }
                }
                self.status_message = Some("Undo: group membership".to_string());
            }
            UndoItem::LibraryMetaChanged { previous } => {
                self.undo_library_changes(previous);
            }
            UndoItem::FilenamesSynced {
                entry_key,
                old_file_value,
                renames,
            } => {
                return self.undo_filename_sync(&entry_key, old_file_value, renames);
            }
        }
        true
    }

    // ── Settings action handler ───────────────────────────────────────────

    fn handle_settings_action(&mut self, action: Action) {
        match action {
            Action::EnterSettings => {
                let mut s = self.new_settings_state();
                let row_count = s.rows.len();
                if self.last_settings_cursor < row_count {
                    s.cursor = self.last_settings_cursor;
                }
                self.settings_state = Some(s);
                self.mode = InputMode::Settings;
            }
            Action::ExitSettings => {
                if let Some(ref s) = self.settings_state {
                    self.last_settings_cursor = s.cursor;
                }
                self.settings_state = None;
                self.mode = InputMode::Normal;
            }
            Action::SettingsMoveDown => {
                if let Some(ref mut s) = self.settings_state {
                    s.move_down();
                }
            }
            Action::SettingsMoveUp => {
                if let Some(ref mut s) = self.settings_state {
                    s.move_up();
                }
            }
            Action::SettingsMoveToTop => {
                if let Some(ref mut s) = self.settings_state {
                    s.move_to_top();
                }
            }
            Action::SettingsMoveToBottom => {
                if let Some(ref mut s) = self.settings_state {
                    s.move_to_bottom();
                }
            }
            Action::SettingsPageDown => {
                if let Some(ref mut s) = self.settings_state {
                    s.move_page_down();
                }
            }
            Action::SettingsPageUp => {
                if let Some(ref mut s) = self.settings_state {
                    s.move_page_up();
                }
            }
            Action::SettingsToggle => {
                if let Some(ref mut s) = self.settings_state {
                    if s.selected_item()
                        .map(|i| i.value.is_cyclic())
                        .unwrap_or(false)
                    {
                        s.toggle_selected();
                        s.apply_to_config(&mut self.config);
                        self.commit_settings_edit();
                    }
                }
            }
            Action::SettingsEdit => {
                if let Some(ref s) = self.settings_state {
                    if s.selected_is_column() {
                        if let Some(idx) = s.selected_column_index() {
                            let width_spec = s
                                .columns
                                .get(idx)
                                .map(|(_, _, w)| w.clone())
                                .unwrap_or_default();
                            self.field_editor_state = Some(FieldEditorState::new(
                                "Width (fixed:N / percent:N / flex [max:N])",
                                &width_spec,
                            ));
                            self.pending_action =
                                Some(PendingAction::EditColumnWidth { index: idx });
                            self.mode = InputMode::Editing;
                        }
                    } else if s.selected_is_field_group() {
                        if let Some(idx) = s.selected_field_group_index() {
                            let fields_csv = s
                                .field_groups
                                .get(idx)
                                .map(|(_, f)| f.clone())
                                .unwrap_or_default();
                            self.field_editor_state = Some(FieldEditorState::new(
                                "Fields (comma-separated)",
                                &fields_csv,
                            ));
                            self.pending_action =
                                Some(PendingAction::EditFieldGroupFields { index: idx });
                            self.mode = InputMode::Editing;
                        }
                    } else if let Some(id) = s.selected_id() {
                        let is_str = s
                            .selected_item()
                            .map(|i| matches!(i.value, SettingValue::Str(_)))
                            .unwrap_or(false);
                        if is_str {
                            let current = s.selected_value_str();
                            let label = s
                                .selected_item()
                                .map(|i| i.label.clone())
                                .unwrap_or_else(|| id.to_string());
                            let setting_id = id.to_string();
                            self.field_editor_state = Some(FieldEditorState::new(&label, &current));
                            self.pending_action = Some(PendingAction::EditSetting { setting_id });
                            self.mode = InputMode::Editing;
                        }
                    }
                }
            }
            Action::SettingsAddFieldGroup => {
                if self.settings_state.is_some() {
                    let in_columns = self
                        .settings_state
                        .as_ref()
                        .map(|s| s.current_section() == Some("Columns"))
                        .unwrap_or(false);
                    if in_columns {
                        self.field_editor_state = Some(FieldEditorState::new(
                            "Column field name (field or field|header)",
                            "",
                        ));
                        self.pending_action = Some(PendingAction::AddColumn);
                    } else {
                        self.field_editor_state =
                            Some(FieldEditorState::new("New field group name", ""));
                        self.pending_action = Some(PendingAction::AddFieldGroup);
                    }
                    self.mode = InputMode::Editing;
                }
            }
            Action::SettingsDeleteFieldGroup => {
                if let Some(ref mut s) = self.settings_state {
                    let deleted = if s.selected_is_column() {
                        s.delete_selected_column()
                    } else {
                        s.delete_selected_field_group()
                    };
                    if deleted {
                        s.apply_to_config(&mut self.config);
                        self.commit_settings_edit();
                    }
                }
            }
            Action::SettingsRenameFieldGroup => {
                if let Some(ref s) = self.settings_state {
                    if s.selected_is_column() {
                        if let Some(idx) = s.selected_column_index() {
                            let current = s
                                .columns
                                .get(idx)
                                .map(|(f, h, _)| {
                                    if f == h {
                                        f.clone()
                                    } else {
                                        format!("{}|{}", f, h)
                                    }
                                })
                                .unwrap_or_default();
                            self.field_editor_state =
                                Some(FieldEditorState::new("field or field|header", &current));
                            self.pending_action = Some(PendingAction::RenameColumn { index: idx });
                            self.mode = InputMode::Editing;
                        }
                    } else if let Some(idx) = s.selected_field_group_index() {
                        let name = s
                            .field_groups
                            .get(idx)
                            .map(|(n, _)| n.clone())
                            .unwrap_or_default();
                        self.field_editor_state = Some(FieldEditorState::new("Group name", &name));
                        self.pending_action = Some(PendingAction::RenameFieldGroup { index: idx });
                        self.mode = InputMode::Editing;
                    }
                }
            }
            Action::SettingsExport => {
                self.field_editor_state =
                    Some(FieldEditorState::for_path("Export path", "bibtui.yaml"));
                self.path_completions.clear();
                self.pending_action = Some(PendingAction::ExportSettings);
                self.mode = InputMode::Editing;
            }
            Action::SettingsExportLibrary => self.request_library_export(),
            Action::SettingsImport => {
                self.field_editor_state = Some(FieldEditorState::for_path("Import path", ""));
                self.path_completions.clear();
                self.pending_action = Some(PendingAction::ImportSettings);
                self.mode = InputMode::Editing;
            }
            _ => {}
        }
    }
}

/// Return sorted filesystem completions for `prefix`.
///
/// The prefix is split into a directory part and a name stem.  All entries
/// in that directory whose names start with the stem are returned.
/// Directory entries are returned with a trailing `/`.
/// Expand a leading `~` to the user's home directory (Unix/macOS).
/// Returns the input unchanged if `~` cannot be resolved or is not present.
/// Parse `"field"` or `"field|header"` into `(field, header)`.
/// When no `|` separator is present, the header defaults to the field name.
fn parse_field_header(s: &str) -> (String, String) {
    if let Some(pos) = s.find('|') {
        let field = s[..pos].trim().to_string();
        let header = s[pos + 1..].trim().to_string();
        let header = if header.is_empty() {
            field.clone()
        } else {
            header
        };
        (field, header)
    } else {
        let field = s.trim().to_string();
        (field.clone(), field)
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod review_tests;

#[cfg(test)]
mod library_tests;

#[cfg(test)]
mod group_tests;

#[cfg(test)]
mod dedup_tests;

#[cfg(test)]
mod editing_tests;

#[cfg(test)]
mod completion_tests;
#[cfg(test)]
mod edge_case_tests;
