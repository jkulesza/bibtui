//! Save pipeline: filename sync, save actions, violations, and
//! raw-file synchronization.

use super::attachments::{describe_owners, AttachmentOwners, FileId};
use super::*;

#[derive(Debug, thiserror::Error)]
pub(super) enum SaveError {
    #[error(
        "Save refused: bibliography changed outside bibtui; reload it, or use :w! to overwrite (the external version is kept in .bib.bak)"
    )]
    ExternalChange,
    #[error("Save refused: {} is read-only; use :w! to write it anyway", .0.display())]
    ReadOnly(PathBuf),
    #[error("Save failed: {0}")]
    Plan(String),

    #[error("Backup failed: {0}")]
    Backup(std::io::Error),
    #[error("Save failed: {0}")]
    Write(std::io::Error),
}

#[derive(Clone)]
struct SaveState {
    database: Database,
    undo: Vec<UndoItem>,
    generation: Option<usize>,
    deleted: Vec<usize>,
    sorted: Vec<String>,
    detail_key: Option<String>,
    dirty: bool,
    view_dirty: bool,
}

impl SaveState {
    fn capture(app: &App) -> Self {
        Self {
            database: app.database.clone(),
            undo: app.undo_stack.clone(),
            generation: app.save_generation,
            deleted: app.deleted_raw_indices.clone(),
            sorted: app.sorted_keys.clone(),
            detail_key: app.detail_entry_key.clone(),
            dirty: app.dirty,
            view_dirty: app.view_dirty,
        }
    }
    /// Install `self` into `app` and return the state it replaces, moving
    /// rather than cloning the database and undo stack.
    fn swap_into(self, app: &mut App) -> Self {
        Self {
            database: std::mem::replace(&mut app.database, self.database),
            undo: std::mem::replace(&mut app.undo_stack, self.undo),
            generation: std::mem::replace(&mut app.save_generation, self.generation),
            deleted: std::mem::replace(&mut app.deleted_raw_indices, self.deleted),
            sorted: std::mem::replace(&mut app.sorted_keys, self.sorted),
            detail_key: std::mem::replace(&mut app.detail_entry_key, self.detail_key),
            dirty: std::mem::replace(&mut app.dirty, self.dirty),
            view_dirty: std::mem::replace(&mut app.view_dirty, self.view_dirty),
        }
    }

    fn restore(self, app: &mut App) {
        app.database = self.database;
        app.undo_stack = self.undo;
        app.save_generation = self.generation;
        app.deleted_raw_indices = self.deleted;
        app.sorted_keys = self.sorted;
        app.detail_entry_key = self.detail_key;
        app.dirty = self.dirty;
        app.view_dirty = self.view_dirty;
    }
}

pub(super) struct SavePlan {
    original: Database,
    path: PathBuf,
    staged: SaveState,
    output: String,
    renames: Vec<PlannedRename>,
    /// Attachments that need renaming but cannot be (missing from disk).
    skipped: Vec<String>,
    /// File contents the plan expects on disk until it is persisted.
    baseline: Option<Vec<u8>>,
    /// The plan deliberately overwrites changes made outside bibtui (`:w!`).
    overrides_external: bool,
}

impl SavePlan {
    /// The attachment renames this save will make, as (from, to) paths.
    pub(super) fn rename_preview(&self) -> Vec<(String, String)> {
        self.renames
            .iter()
            .map(|p| {
                (
                    p.old_abs.display().to_string(),
                    p.new_abs.display().to_string(),
                )
            })
            .collect()
    }
}

impl App {
    /// Synchronize all attachments, retaining successful changes and reporting
    /// failures individually. A manual bulk sync is a single undo operation.
    pub(super) fn sync_filenames(&mut self, force: bool) {
        if !force && !self.config.save.sync_filenames {
            return;
        }
        let (undo, errors) = self.rename_files(None);
        if !undo.is_empty() {
            self.push_undo(UndoItem::Batch(undo));
        }
        self.status_message = Some(if errors.is_empty() {
            "Filenames synced to citation keys".to_string()
        } else {
            format!("File rename errors: {}", errors.join("; "))
        });
    }

    pub(super) fn sync_entry_filename(&mut self) {
        let Some(key) = self.detail_entry_key.clone() else {
            return;
        };
        if !self
            .database
            .entries
            .get(&key)
            .is_some_and(|e| e.fields.contains_key("file"))
        {
            self.status_message = Some("No file attachment to sync".into());
            return;
        }
        let (undo, errors) = self.rename_files(Some(&key));
        let changed = !undo.is_empty();
        match <[UndoItem; 1]>::try_from(undo) {
            Ok([item]) => self.push_undo(item),
            Err(undo) if changed => self.push_undo(UndoItem::Batch(undo)),
            Err(_) => {}
        }
        self.status_message = Some(if !errors.is_empty() {
            format!("File rename errors: {}", errors.join("; "))
        } else if changed {
            "File renamed to match citation key".into()
        } else {
            "File already matches citation key".into()
        });
    }

    /// Rename the attachments of entry `only`, or of every entry, and return
    /// one undo item per renamed file along with what went wrong.
    fn rename_files(&mut self, only: Option<&str>) -> (Vec<UndoItem>, Vec<String>) {
        let file_dir = effective_file_dir(
            &self.bib_path,
            self.database.jabref_meta.file_directory.as_deref(),
        );
        let owners = self.attachment_owners();
        let (plans, skipped) = plan_library_renames(&self.database, only, &file_dir, &owners);
        let mut undo = Vec::new();
        let mut errors: Vec<String> = skipped
            .into_iter()
            .map(|note| format!("not renamed: {note}"))
            .collect();
        for plan in plans {
            match self.save_io.rename_attachment(&plan.old_abs, &plan.new_abs) {
                Ok(()) => undo.extend(record_rename(&mut self.database, &plan)),
                Err(error) => errors.push(format!(
                    "rename {} to {}: {}",
                    plan.old_abs.display(),
                    plan.new_abs.display(),
                    error
                )),
            }
        }
        if let (Some(key), Some(detail)) = (&self.detail_entry_key, &mut self.detail_state) {
            if let Some(entry) = self.database.entries.get(key) {
                detail.refresh(entry);
            }
        }
        (undo, errors)
    }

    pub(super) fn undo_filename_sync(
        &mut self,
        key: &str,
        old_value: String,
        renames: Vec<(PathBuf, PathBuf)>,
    ) -> bool {
        let file_dir = effective_file_dir(
            &self.bib_path,
            self.database.jabref_meta.file_directory.as_deref(),
        );
        let old_files = parse_file_field(&old_value);
        let mut files = self
            .database
            .entries
            .get(key)
            .and_then(|e| e.fields.get("file"))
            .map(|v| parse_file_field(v))
            .unwrap_or_default();
        let mut errors = Vec::new();
        for (new_abs, old_abs) in renames.into_iter().rev() {
            match self.save_io.rename_attachment(&new_abs, &old_abs) {
                Ok(()) => {
                    for file in &mut files {
                        if crate::util::open::resolve_file_path(&file.path, &file_dir) == new_abs {
                            if let Some(original) = old_files.iter().find(|f| {
                                crate::util::open::resolve_file_path(&f.path, &file_dir) == old_abs
                            }) {
                                *file = original.clone();
                            }
                        }
                    }
                }
                Err(error) => errors.push(format!("rename {}: {}", new_abs.display(), error)),
            }
        }
        if let Some(entry) = self.database.entries.get_mut(key) {
            entry.fields.insert(
                "file".into(),
                if errors.is_empty() {
                    old_value
                } else {
                    serialize_file_field(&files)
                },
            );
            entry.dirty = true;
            if self.detail_entry_key.as_deref() == Some(key) {
                if let Some(detail) = self.detail_state.as_mut() {
                    detail.refresh(entry);
                }
            }
        }
        self.status_message = Some(if errors.is_empty() {
            "Undo: filename sync".into()
        } else {
            format!("Undo errors: {}", errors.join("; "))
        });
        errors.is_empty()
    }

    /// Compute the (old_filename, new_filename) pairs that `sync_filenames`
    /// would rename, without touching the filesystem.  Returns an empty vec
    /// when nothing would change.  When `force` is false the config guard is
    /// respected and an empty vec is returned if sync is disabled.
    pub(super) fn compute_sync_renames(&self, force: bool) -> Vec<(String, String)> {
        if !force && !self.config.save.sync_filenames {
            return Vec::new();
        }

        let file_dir = effective_file_dir(
            &self.bib_path,
            self.database.jabref_meta.file_directory.as_deref(),
        );

        let mut renames = Vec::new();
        let owners = self.attachment_owners();
        // Share planning with the actual sync so the preview omits the same
        // attachments.
        let (plans, _) = plan_library_renames(&self.database, None, &file_dir, &owners);
        let name = |path: &std::path::Path| {
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        for plan in plans {
            // Show the directory-relative context for absolute paths.
            let old_display = if std::path::Path::new(&plan.old_rel_path).is_absolute() {
                plan.old_abs
                    .strip_prefix(&file_dir)
                    .unwrap_or(&plan.old_abs)
                    .to_string_lossy()
                    .into_owned()
            } else {
                name(&plan.old_abs)
            };
            renames.push((old_display, name(&plan.new_abs)));
        }

        renames.sort();
        renames
    }

    /// Trigger a manual filename-sync: show the preview dialog if any files
    /// would be renamed, or display a status message if everything is already
    /// in sync.  Works regardless of the `sync_filenames` config setting.
    pub(super) fn request_sync_filenames(&mut self) {
        let renames = self.compute_sync_renames(true);
        if renames.is_empty() {
            self.status_message =
                Some("All filenames already match their citation keys".to_string());
        } else {
            self.dialog_state = Some(DialogState::file_sync_preview(renames));
            self.pending_action = Some(PendingAction::SyncFilenamesOnly);
            self.mode = InputMode::Dialog;
        }
    }

    /// Preview and execute the same immutable plan based on final field values
    /// and citation keys. No files or live document state change during planning.
    pub(super) fn request_save(&mut self, and_quit: bool) {
        self.request_save_with(and_quit, false);
    }

    /// `force` (`:w!`) accepts the current on-disk file as the baseline, so a
    /// bibliography changed outside bibtui is overwritten. The external version
    /// is always backed up to `.bib.bak` first.
    pub(super) fn request_save_with(&mut self, and_quit: bool, force: bool) {
        let plan = match self.prepare_save_plan(force) {
            Ok(plan) => plan,
            Err(error) => {
                self.status_message = Some(error.to_string());
                self.dirty = true;
                return;
            }
        };
        let preview = plan.rename_preview();
        self.pending_save = Some(plan);
        if preview.is_empty() {
            if self.save() && and_quit {
                self.should_quit = true;
            }
        } else {
            self.dialog_state = Some(DialogState::file_sync_preview(preview));
            self.pending_action = Some(if and_quit {
                PendingAction::SaveAndQuit
            } else {
                PendingAction::Save
            });
            self.mode = InputMode::Dialog;
        }
    }

    pub(super) fn save(&mut self) -> bool {
        let plan = self
            .pending_save
            .take()
            .map(Ok)
            .unwrap_or_else(|| self.prepare_save_plan(false));
        let mut skipped = Vec::new();
        let result = plan.and_then(|plan| {
            skipped = plan.skipped.clone();
            self.execute_save_plan(plan)
        });
        match result {
            Ok(()) => {
                let mut message = format!("Saved to {}", self.bib_path.display());
                if !skipped.is_empty() {
                    message.push_str(&format!(
                        "; {} attachment{} not renamed: {}",
                        skipped.len(),
                        if skipped.len() == 1 { "" } else { "s" },
                        skipped.join("; ")
                    ));
                }
                self.status_message = Some(message);
                true
            }
            Err(error) => {
                self.dirty = true;
                self.status_message = Some(error.to_string());
                false
            }
        }
    }

    fn verify_disk_contents(
        &self,
        expected: &Option<Vec<u8>>,
    ) -> std::result::Result<(), SaveError> {
        let current = self
            .save_io
            .read(&self.bib_path)
            .map_err(SaveError::Write)?;
        if current != *expected {
            return Err(SaveError::ExternalChange);
        }
        Ok(())
    }

    pub(super) fn prepare_save_plan(
        &mut self,
        force: bool,
    ) -> std::result::Result<SavePlan, SaveError> {
        let baseline = if force {
            self.save_io
                .read(&self.bib_path)
                .map_err(SaveError::Write)?
        } else {
            self.verify_disk_contents(&self.saved_contents)?;
            // Saving replaces the file, which its own permissions do not stop.
            if std::fs::metadata(&self.bib_path).is_ok_and(|m| m.permissions().readonly()) {
                return Err(SaveError::ReadOnly(self.bib_path.clone()));
            }
            self.saved_contents.clone()
        };
        let overrides_external = baseline != self.saved_contents;
        let before = SaveState::capture(self);
        self.apply_save_actions();
        if self.config.save.save_action_regenerate_citekeys
            && self.regen_all_citekeys_impl(true) > 0
        {
            self.sorted_keys = sort_entries(&self.database.entries, &self.sort);
        }
        let file_dir = effective_file_dir(
            &self.bib_path,
            self.database.jabref_meta.file_directory.as_deref(),
        );
        let mut renames = Vec::new();
        let mut skipped = Vec::new();
        let mut undo = Vec::new();
        if self.config.save.sync_filenames {
            let owners = self.attachment_owners();
            (renames, skipped) = plan_library_renames(&self.database, None, &file_dir, &owners);
            for plan in &renames {
                undo.extend(record_rename(&mut self.database, plan));
            }
        }
        if !undo.is_empty() {
            self.push_undo(UndoItem::Batch(undo));
        }
        self.sync_dirty_entries();
        self.sort_entries_for_save();
        if crate::bib::writer::line_break_of(baseline.as_deref().unwrap_or_default()) == "\r\n" {
            crate::bib::writer::unify_line_breaks(&mut self.database.raw_file, "\r\n");
        }
        crate::bib::writer::normalize_separators(&mut self.database.raw_file);
        let output = write_bib_file(&self.database.raw_file);
        // Two database copies per save: the pre-save snapshot (restored into
        // the app) and `original` for detecting changes during the preview.
        let original = before.database.clone();
        let staged = before.swap_into(self);
        let plan = SavePlan {
            original,
            path: self.bib_path.clone(),
            staged,
            output,
            renames,
            skipped,
            baseline,
            overrides_external,
        };
        self.validate_save_renames(&plan)?;
        // The output must parse back to the staged entries; otherwise an edit
        // (or save action) would be reported as saved but lost on reload.
        crate::bib::validate::verify_reload(&plan.output, &plan.staged.database).map_err(
            |problem| {
                SaveError::Plan(format!(
                    "{problem}; nothing was written (fix the entry and save again)"
                ))
            },
        )?;
        Ok(plan)
    }

    fn validate_save_renames(&self, plan: &SavePlan) -> std::result::Result<(), SaveError> {
        use std::collections::HashSet;
        if plan.renames.is_empty() {
            return Ok(());
        }
        // Shared sources were already excluded by plan_filename_renames;
        // re-check against the current library in case it changed since.
        let owners = self.attachment_owners();
        let mut targets = HashSet::new();
        // Files moved away by the renames before the current one.
        let mut moved = HashSet::new();
        for rename in &plan.renames {
            let shared = owners
                .get(&FileId::of(&rename.old_abs))
                .is_some_and(|keys| keys.len() > 1);
            if shared {
                return Err(SaveError::Plan(format!(
                    "shared attachment {} cannot be renamed to one citation key",
                    rename.old_abs.display()
                )));
            }
            // An existing target is acceptable only when it is the source
            // itself (a case-only rename on a case-insensitive filesystem).
            let occupied = std::fs::symlink_metadata(&rename.new_abs).is_ok()
                && !crate::util::persistence::same_file(&rename.old_abs, &rename.new_abs)
                && !moved.contains(&FileId::of(&rename.new_abs));
            moved.insert(FileId::of(&rename.old_abs));
            if !targets.insert(rename.new_abs.clone()) || occupied {
                return Err(SaveError::Plan(format!(
                    "attachment target {} already exists or is used twice",
                    rename.new_abs.display()
                )));
            }
        }
        Ok(())
    }

    fn execute_save_plan(&mut self, plan: SavePlan) -> std::result::Result<(), SaveError> {
        if self.database != plan.original || self.bib_path != plan.path {
            return Err(SaveError::Plan(
                "library changed during the preview; save again to review a new plan".into(),
            ));
        }
        self.verify_disk_contents(&plan.baseline)?;
        self.validate_save_renames(&plan)?;
        // Output is fully serialized before either backup or attachment mutation.
        // An overwritten external version is always backed up.
        if (self.config.general.backup_on_save || plan.overrides_external)
            && plan.baseline.is_some()
        {
            self.save_io
                .backup(&self.bib_path, &self.bib_path.with_extension("bib.bak"))
                .map_err(SaveError::Backup)?;
        }
        self.verify_disk_contents(&plan.baseline)?;
        let mut completed = Vec::new();
        let result = (|| {
            for rename in &plan.renames {
                self.save_io
                    .rename_attachment(&rename.old_abs, &rename.new_abs)
                    .map_err(SaveError::Write)?;
                completed.push(rename);
            }
            self.verify_disk_contents(&plan.baseline)?;
            self.save_io
                .persist(&self.bib_path, plan.output.as_bytes())
                .map_err(SaveError::Write)
        })();
        if let Err(error) = result {
            let mut recovery_errors = Vec::new();
            for rename in completed.into_iter().rev() {
                if let Err(recovery) = self
                    .save_io
                    .rename_attachment(&rename.new_abs, &rename.old_abs)
                {
                    self.retain_unreversed_rename(rename);
                    recovery_errors.push(format!(
                        "{} remains at {}: {}",
                        rename.old_abs.display(),
                        rename.new_abs.display(),
                        recovery
                    ));
                }
            }
            return Err(if recovery_errors.is_empty() {
                error
            } else {
                SaveError::Plan(format!(
                    "{}; attachment recovery failed: {}",
                    error,
                    recovery_errors.join("; ")
                ))
            });
        }
        plan.staged.restore(self);
        self.duplicated_raw.clear();
        self.refresh_view();
        self.saved_contents = Some(plan.output.into_bytes());
        self.save_generation = Some(self.undo_stack.len());
        self.dirty = false;
        for entry in self.database.entries.values_mut() {
            entry.dirty = false;
        }
        if let (Some(key), Some(detail)) = (&self.detail_entry_key, &mut self.detail_state) {
            if let Some(entry) = self.database.entries.get(key) {
                detail.refresh(entry);
            }
        }
        Ok(())
    }

    fn retain_unreversed_rename(&mut self, rename: &PlannedRename) {
        let file_dir = effective_file_dir(
            &self.bib_path,
            self.database.jabref_meta.file_directory.as_deref(),
        );
        let mut undo = Vec::new();
        for (key, entry) in &mut self.database.entries {
            let Some(old_value) = entry.fields.get("file").cloned() else {
                continue;
            };
            let mut files = parse_file_field(&old_value);
            let mut changed = false;
            for file in &mut files {
                if crate::util::open::resolve_file_path(&file.path, &file_dir) == rename.old_abs {
                    file.path = rename.new_rel_path.clone();
                    changed = true;
                }
            }
            if changed {
                entry
                    .fields
                    .insert("file".into(), serialize_file_field(&files));
                entry.dirty = true;
                undo.push(UndoItem::FilenamesSynced {
                    entry_key: key.clone(),
                    old_file_value: old_value,
                    renames: vec![(rename.new_abs.clone(), rename.old_abs.clone())],
                });
            }
        }
        if !undo.is_empty() {
            self.push_undo(UndoItem::Batch(undo));
        }
        self.save_generation = None;
    }

    /// Dry-run of [`apply_save_actions`]: returns every field that *would* change
    /// without mutating the database.  Violations are listed in the same stable
    /// order as the real save actions, and — because both paths share
    /// [`compute_save_transforms`] — the predicted new values match exactly what
    /// a subsequent save produces.
    pub(super) fn compute_violations(&self) -> Vec<Violation> {
        let cfg = &self.config.save;
        let mut violations: Vec<Violation> = Vec::new();

        for (key, entry) in &self.database.entries {
            let expressions = self.unchanged_expression_fields(entry);
            for t in self
                .save_transforms(cfg, entry)
                .into_iter()
                .filter(|t| !expressions.contains(&t.field))
            {
                violations.push(Violation {
                    entry_key: key.clone(),
                    field: t.field,
                    old_value: t.old_value,
                    new_value: t.new_value,
                    action_name: t.action_name,
                });
            }
        }

        violations
    }

    /// [`compute_save_transforms`], where a `journal` changed since the last
    /// save replaces the name kept in `journal_full` instead of being
    /// overwritten by it.
    fn save_transforms(
        &self,
        cfg: &crate::config::schema::SaveConfig,
        entry: &Entry,
    ) -> Vec<FieldTransform> {
        if !cfg.save_action_abbreviate_journal || !self.journal_was_replaced(cfg, entry) {
            return compute_save_transforms(cfg, entry);
        }
        let mut renamed = entry.clone();
        let old_full = renamed.fields.shift_remove("journal_full");
        let mut transforms = compute_save_transforms(cfg, &renamed);
        if let Some(t) = transforms.iter_mut().find(|t| t.field == "journal_full") {
            t.old_value = old_full.unwrap_or_default();
        }
        transforms
    }

    /// Whether `journal` was edited since the last save to something other than
    /// a form of the name in `journal_full`, which was itself left alone.
    fn journal_was_replaced(&self, cfg: &crate::config::schema::SaveConfig, entry: &Entry) -> bool {
        let Some(RawItem::Entry(raw)) = self.database.raw_file.items.get(entry.raw_index) else {
            return false;
        };
        let saved = |name: &str| {
            raw.fields
                .iter()
                .find(|f| f.name.eq_ignore_ascii_case(name))
                .map(|f| f.resolved.as_str())
        };
        let current = |name: &str| entry.fields.get(name).map(String::as_str);
        let (Some(journal), Some(full)) = (current("journal"), current("journal_full")) else {
            return false;
        };
        journal != full
            && saved("journal") != Some(journal)
            && saved("journal_full") == Some(full)
            && crate::util::journal::abbreviate_journal(full, &cfg.journal_abbreviations) != journal
    }

    /// The entry in the file that `entry` was read from or duplicated from.
    fn raw_source(&self, entry: &Entry) -> Option<&RawEntry> {
        match self.database.raw_file.items.get(entry.raw_index) {
            Some(RawItem::Entry(raw)) => Some(raw),
            Some(_) => None,
            // A new entry: the one it shares the most values with. Only values
            // that are still equal are taken over, so a wrong guess does no harm.
            None => self
                .duplicated_raw
                .iter()
                .map(|raw| {
                    let shared = raw
                        .fields
                        .iter()
                        .filter(|f| entry.fields.get(&f.name) == Some(&f.resolved))
                        .count();
                    (shared, raw)
                })
                .filter(|(shared, _)| *shared > 0)
                .max_by_key(|(shared, _)| *shared)
                .map(|(_, raw)| raw),
        }
    }

    /// Fields of `entry` still holding the value of an `@String` reference or
    /// `#` concatenation from the file. Save actions leave these alone: the
    /// value comes from the expression (an abbreviation or escape belongs in
    /// the `@String` definition), and rewriting it would replace the
    /// reference with a literal copy.
    fn unchanged_expression_fields(&self, entry: &Entry) -> std::collections::HashSet<String> {
        match self.raw_source(entry) {
            Some(raw) => raw
                .fields
                .iter()
                .filter(|f| f.value.is_expression())
                .filter(|f| entry.fields.get(&f.name) == Some(&f.resolved))
                .map(|f| f.name.clone())
                .collect(),
            _ => std::collections::HashSet::new(),
        }
    }

    /// Apply the enabled save actions to every entry in the database.
    ///
    /// Entries whose fields change are marked dirty so they are re-serialised.
    /// The transform ordering is defined by [`compute_save_transforms`], which is
    /// also what the dry-run validator uses, so validate and save never drift.
    pub(super) fn apply_save_actions(&mut self) {
        let cfg = self.config.save.clone();
        let keys: Vec<String> = self.database.entries.keys().cloned().collect();

        for key in &keys {
            let transforms: Vec<FieldTransform> = match self.database.entries.get(key) {
                Some(e) => {
                    let expressions = self.unchanged_expression_fields(e);
                    self.save_transforms(&cfg, e)
                        .into_iter()
                        .filter(|t| !expressions.contains(&t.field))
                        .collect()
                }
                None => continue,
            };
            if transforms.is_empty() {
                continue;
            }
            if let Some(entry) = self.database.entries.get_mut(key) {
                for t in transforms {
                    entry.fields.insert(t.field, t.new_value);
                }
                entry.dirty = true;
            }
        }
    }

    pub(super) fn sync_dirty_entries(&mut self) {
        let sort_fields = self.config.save.field_order == "alphabetical";
        let newline =
            crate::bib::writer::line_break_of(self.saved_contents.as_deref().unwrap_or_default());
        // When alphabetical ordering is enabled, re-serialize all entries (not just
        // dirty ones) so that existing entries also get their fields reordered.
        let keys_to_sync: Vec<String> = self
            .database
            .entries
            .iter()
            .filter(|(_, e)| e.dirty || sort_fields)
            .map(|(k, _)| k.clone())
            .collect();

        // Phase 1: update existing raw items in place. These don't change the
        // item count, so every recorded raw_index (including the queued deletion
        // indices) stays valid throughout this phase.
        let mut new_keys: Vec<String> = Vec::new();
        for key in keys_to_sync {
            if let Some(entry) = self.database.entries.get(&key) {
                if entry.raw_index < self.database.raw_file.items.len() {
                    // Reuse the original raw values for fields the user did not
                    // change (preserves `#` concatenation and @String references).
                    let original = match &self.database.raw_file.items[entry.raw_index] {
                        RawItem::Entry(re) => Some(re),
                        _ => None,
                    };
                    let serialized = serialize_entry_with(
                        entry,
                        self.config.save.align_fields,
                        sort_fields,
                        original,
                        newline,
                    );
                    let merged_fields = merged_raw_fields(entry, original);
                    self.database.raw_file.items[entry.raw_index] = RawItem::Entry(RawEntry {
                        entry_type: entry.entry_type.display_name().to_string(),
                        citation_key: entry.citation_key.clone(),
                        // Keep raw values so a later save can still tell
                        // which fields are unchanged.
                        fields: merged_fields,
                        raw_text: serialized,
                    });
                } else {
                    new_keys.push(key);
                }
            }
        }

        // Phase 2: remove raw items for deleted entries. The queued indices are
        // relative to the pre-save layout, so this must run before any insertion.
        // Process in reverse index order so earlier removals don't shift later ones.
        if !self.deleted_raw_indices.is_empty() {
            let mut to_remove = std::mem::take(&mut self.deleted_raw_indices);
            to_remove.sort_unstable_by(|a, b| b.cmp(a)); // descending
            to_remove.dedup();
            for idx in to_remove {
                if idx < self.database.raw_file.items.len() {
                    self.database.raw_file.items.remove(idx);
                    // Also remove the preceding blank Preamble separator if present
                    if idx > 0 {
                        if let Some(RawItem::Preamble(s)) =
                            self.database.raw_file.items.get(idx - 1)
                        {
                            if s.trim().is_empty() {
                                self.database.raw_file.items.remove(idx - 1);
                            }
                        }
                    }
                }
            }
        }

        // Phase 3: insert new entries (raw_index == usize::MAX) before the JabRef
        // @Comment blocks.
        for key in new_keys {
            if let Some(entry) = self.database.entries.get(&key) {
                let original = self.raw_source(entry).cloned();
                let serialized = serialize_entry_with(
                    entry,
                    self.config.save.align_fields,
                    sort_fields,
                    original.as_ref(),
                    newline,
                );
                let insert_pos = self
                    .database
                    .raw_file
                    .items
                    .iter()
                    .position(|item| matches!(item, RawItem::Comment { .. }))
                    .unwrap_or(self.database.raw_file.items.len());

                // Insert: blank line, entry, blank line (before @Comment).
                // normalize_separators will collapse any excess, ensuring exactly
                // one blank line on each side of the new entry.
                self.database
                    .raw_file
                    .items
                    .insert(insert_pos, RawItem::Preamble("\n".to_string()));
                self.database.raw_file.items.insert(
                    insert_pos + 1,
                    RawItem::Entry(RawEntry {
                        entry_type: entry.entry_type.display_name().to_string(),
                        citation_key: entry.citation_key.clone(),
                        fields: merged_raw_fields(entry, original.as_ref()),
                        raw_text: serialized,
                    }),
                );
                self.database
                    .raw_file
                    .items
                    .insert(insert_pos + 2, RawItem::Preamble("\n".to_string()));
            }
        }

        // Phase 4: rebuild raw_index for every entry. The removals and insertions
        // above shift item positions, and this must hold even when entry sorting
        // is disabled (sort_entries_for_save only rebuilds when it actually sorts).
        for (i, item) in self.database.raw_file.items.iter().enumerate() {
            if let RawItem::Entry(re) = item {
                if let Some(db_entry) = self.database.entries.get_mut(&re.citation_key) {
                    db_entry.raw_index = i;
                }
            }
        }
    }

    /// Reorder `Entry` slots in `raw_file.items` according to `config.save.entry_sort_order`,
    /// then rebuild `raw_index` in all database entries so future saves remain correct.
    pub(super) fn sort_entries_for_save(&mut self) {
        if self.config.save.entry_sort_order == "none" {
            return;
        }

        // Positions of every Entry item in the raw list.
        let entry_indices: Vec<usize> = self
            .database
            .raw_file
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| {
                if matches!(item, RawItem::Entry(_)) {
                    Some(i)
                } else {
                    None
                }
            })
            .collect();

        if entry_indices.len() < 2 {
            return;
        }

        // Extract those items, sort them by citation key (case-insensitive).
        let mut sorted: Vec<RawItem> = entry_indices
            .iter()
            .map(|&i| self.database.raw_file.items[i].clone())
            .collect();
        sorted.sort_by_cached_key(|item| match item {
            RawItem::Entry(entry) => entry.citation_key.to_lowercase(),
            _ => String::new(),
        });

        // Write them back into the same index slots (non-entry items stay put).
        for (&idx, item) in entry_indices.iter().zip(sorted) {
            self.database.raw_file.items[idx] = item;
        }

        // Rebuild raw_index for every database entry so future saves are correct.
        for (i, item) in self.database.raw_file.items.iter().enumerate() {
            if let RawItem::Entry(re) = item {
                if let Some(db_entry) = self.database.entries.get_mut(&re.citation_key) {
                    db_entry.raw_index = i;
                }
            }
        }
    }
}

use crate::config::library::{NAME_FIELDS as NAMES, TEXT_FIELDS as TEXT};

/// A single net field change produced by the enabled save actions.
pub(super) struct FieldTransform {
    pub field: String,
    pub old_value: String,
    pub new_value: String,
    /// Short label for the save action responsible for this change.
    pub action_name: &'static str,
}

/// Compute the net field changes the enabled save actions would produce for a
/// single entry, in stable action order (unicode→latex first, then escapes,
/// cleanup, normalisations, person-name normalisation, and journal abbreviation
/// last).  This is the single shared pipeline used by both the dry-run
/// validator ([`App::compute_violations`]) and the real save
/// ([`App::apply_save_actions`]), so the predicted and applied values agree.
pub(super) fn compute_save_transforms(
    cfg: &crate::config::schema::SaveConfig,
    entry: &Entry,
) -> Vec<FieldTransform> {
    // Simulate each save action on a per-field working value, accumulating
    // changes so the final value reflects the net effect of all actions.
    let mut field_state: IndexMap<&str, String> = IndexMap::new();
    let relevant: Vec<&str> = TEXT
        .iter()
        .copied()
        .chain(NAMES.iter().copied())
        .chain(["url", "date", "month", "pages", "isbn"])
        .collect();

    for &f in &relevant {
        if let Some(v) = entry.fields.get(f) {
            field_state.insert(f, v.clone());
        }
    }

    macro_rules! transform {
        ($field:expr, $fn:expr) => {{
            if let Some(val) = field_state.get_mut($field) {
                *val = $fn(val.as_str());
            }
        }};
    }

    // 1. Unicode → LaTeX (run first so later escaping sees LaTeX text)
    if cfg.save_action_unicode_to_latex {
        for f in TEXT.iter().copied().chain(NAMES.iter().copied()) {
            transform!(f, unicode_to_latex);
        }
    }
    // 2. Escape underscores
    if cfg.save_action_escape_underscores {
        for f in TEXT.iter().copied() {
            transform!(f, escape_underscores);
        }
    }
    // 3. Escape ampersands
    if cfg.save_action_escape_ampersands {
        for f in TEXT.iter().copied().chain(NAMES.iter().copied()) {
            transform!(f, escape_ampersands);
        }
    }
    // 4. LaTeX cleanup (% escaping, space collapsing)
    if cfg.save_action_latex_cleanup {
        for f in TEXT.iter().copied() {
            transform!(f, latex_cleanup);
        }
    }
    // 5. URL cleanup
    if cfg.save_action_cleanup_url {
        transform!("url", cleanup_url);
    }
    // 6. Ordinals to superscript
    if cfg.save_action_ordinals_to_superscript {
        for f in TEXT.iter().copied() {
            transform!(f, ordinals_to_superscript);
        }
    }
    // 7. Normalise date
    if cfg.save_action_normalize_date {
        transform!("date", normalize_date);
    }
    // 8. Normalise month
    if cfg.save_action_normalize_month {
        transform!("month", normalize_month);
    }
    // 9. Normalise page numbers
    if cfg.save_action_normalize_page_numbers {
        transform!("pages", normalize_page_numbers);
    }
    // 10. Normalise ISBN
    if cfg.save_action_normalize_isbn {
        transform!("isbn", normalize_isbn);
    }
    // 11. Normalise person names
    if cfg.save_action_normalize_names_of_persons {
        for f in NAMES.iter().copied() {
            transform!(f, crate::util::author::normalize_author_names);
        }
    }

    // 12. Abbreviate journal — sync journal, journal_full, journal_abbrev.
    //     Read the post-transform journal value so validate and save agree.
    if cfg.save_action_abbreviate_journal {
        let journal_current = field_state
            .get("journal")
            .cloned()
            .or_else(|| entry.fields.get("journal").cloned())
            .unwrap_or_default();

        if !journal_current.is_empty() {
            // journal_full is the source of truth; fall back to the current
            // (post-transform) journal value on first run.
            let full = entry
                .fields
                .get("journal_full")
                .filter(|v| !v.is_empty())
                .cloned()
                .unwrap_or_else(|| journal_current.clone());

            let abbrev =
                crate::util::journal::abbreviate_journal(&full, &cfg.journal_abbreviations);
            let preferred = if cfg.journal_field_content == "abbreviated" {
                abbrev.clone()
            } else {
                full.clone()
            };

            // Write results back into the working state so each field is emitted
            // exactly once carrying its final value (`journal` overwrites any
            // earlier text-action result in place).
            field_state.insert("journal_full", full);
            field_state.insert("journal_abbrev", abbrev);
            field_state.insert("journal", preferred);
        }
    }

    // 13. Trim padding whitespace.  Unlike every action above this one applies
    //     to *all* fields, and it runs last so it also removes padding the
    //     other actions leave behind (e.g. latex_cleanup collapsing the "  " of
    //     "  Foo" down to a single leading space).
    let mut trim_only: std::collections::HashSet<&str> = std::collections::HashSet::new();
    if cfg.save_action_trim_whitespace {
        // Fields outside the lists above have not been touched yet; pull them
        // into the working state so the trim reaches every field.
        for (field, val) in &entry.fields {
            if !field_state.contains_key(field.as_str()) {
                field_state.insert(field.as_str(), val.clone());
            }
        }
        for (field, val) in field_state.iter_mut() {
            let trimmed = trim_field_whitespace(val);
            if trimmed != *val {
                // When the pipeline above left the value alone, padding is the
                // only thing that changed — attribute it to the trim.
                let orig = entry.fields.get(*field).map(String::as_str).unwrap_or("");
                if val.as_str() == orig {
                    trim_only.insert(*field);
                }
                *val = trimmed;
            }
        }
    }

    // Emit one transform per field whose net value differs from the original.
    let mut transforms = Vec::new();
    for (field, new_val) in &field_state {
        let orig = entry.fields.get(*field).cloned().unwrap_or_default();
        if *new_val != orig {
            transforms.push(FieldTransform {
                field: field.to_string(),
                old_value: orig,
                new_value: new_val.clone(),
                action_name: if trim_only.contains(*field) {
                    "trim_whitespace"
                } else {
                    action_label_for_field(field, cfg)
                },
            });
        }
    }

    transforms
}

/// Return a short label describing which save action is responsible for
/// the change in `field`.  Used in the Validate results popup.
pub(super) fn action_label_for_field(
    field: &str,
    cfg: &crate::config::schema::SaveConfig,
) -> &'static str {
    match field {
        "url" if cfg.save_action_cleanup_url => "cleanup_url",
        "date" if cfg.save_action_normalize_date => "normalize_date",
        "month" if cfg.save_action_normalize_month => "normalize_month",
        "pages" if cfg.save_action_normalize_page_numbers => "normalize_pages",
        "isbn" if cfg.save_action_normalize_isbn => "normalize_isbn",
        "author" | "editor" | "editora" | "editorb" | "editorc" | "bookauthor" | "translator"
            if cfg.save_action_normalize_names_of_persons =>
        {
            "normalize_names"
        }
        "journal_full" | "journal_abbrev" if cfg.save_action_abbreviate_journal => {
            "abbreviate_journal"
        }
        "journal" if cfg.save_action_abbreviate_journal => "abbreviate_journal",
        _ => {
            // For text fields the first applicable action wins (same order as apply_save_actions)
            if cfg.save_action_unicode_to_latex {
                "unicode→latex"
            } else if cfg.save_action_escape_underscores {
                "esc_underscores"
            } else if cfg.save_action_escape_ampersands {
                "esc_ampersands"
            } else if cfg.save_action_latex_cleanup {
                "latex_cleanup"
            } else if cfg.save_action_ordinals_to_superscript {
                "ordinals"
            } else {
                "save_action"
            }
        }
    }
}

pub(super) fn sort_entries(entries: &IndexMap<String, Entry>, sort: &SortConfig) -> Vec<String> {
    let keys: Vec<String> = entries.keys().cloned().collect();

    let field = &sort.field;
    if field == "none" {
        return keys;
    }

    let ascending = sort.ascending;
    let mut keys = keys;
    let cached_key = |key: &String| sort_value_key(field, &get_sort_value(&entries[key], field));
    if ascending {
        keys.sort_by_cached_key(cached_key);
    } else {
        keys.sort_by_cached_key(|key| std::cmp::Reverse(cached_key(key)));
    }

    keys
}

/// Fields that are compared numerically rather than lexically.
const NUMERIC_SORT_FIELDS: &[&str] = &["year", "volume", "number", "pages"];

/// Choose ordering once per field: numeric for numeric fields, lexical for
/// all others. Pair-dependent numeric fallback would violate transitivity.
#[cfg(test)]
pub(super) fn compare_sort_values(field: &str, a: &str, b: &str) -> std::cmp::Ordering {
    sort_value_key(field, a).cmp(&sort_value_key(field, b))
}

fn sort_value_key(field: &str, value: &str) -> (u8, i64, String) {
    if NUMERIC_SORT_FIELDS.contains(&field) {
        numeric_sort_key(field, value)
    } else {
        (0, 0, value.to_string())
    }
}

/// Build an ascending sort key for a numeric field: `(tier, number, text)`.
///
/// Tier 0 is the empty value (sorts first), tier 1 is a value with a numeric
/// key (compared by `number`), and tier 2 is a value with no leading integer
/// (sorts last, compared lexically by `text`).
fn numeric_sort_key(field: &str, value: &str) -> (u8, i64, String) {
    let v = value.trim();
    if v.is_empty() {
        return (0, 0, String::new());
    }
    let parsed = if field == "pages" {
        leading_integer(v)
    } else {
        v.parse::<i64>().ok()
    };
    match parsed {
        Some(n) => (1, n, String::new()),
        None => (2, 0, v.to_string()),
    }
}

/// Parse the leading signed run of ASCII digits as an integer (e.g. `"123--130"` →
/// `Some(123)`). Returns `None` when the value does not start with a digit.
fn leading_integer(v: &str) -> Option<i64> {
    let sign = usize::from(v.starts_with(['-', '+']));
    let end = sign
        + v.as_bytes()[sign..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
    v[..end].parse::<i64>().ok()
}

pub(super) fn get_sort_value(entry: &Entry, field: &str) -> String {
    match field {
        "citation_key" | "key" | "citekey" => entry.citation_key.clone(),
        "entrytype" | "type" => entry.entry_type.display_name().to_string(),
        _ => entry.fields.get(field).cloned().unwrap_or_default(),
    }
}

/// Replace the final component of a stored attachment path with `name`,
/// keeping everything before it byte-for-byte.
fn replace_file_name(path: &str, name: &str) -> String {
    let is_separator = |c: char| c == '/' || (cfg!(windows) && c == '\\');
    match path.rfind(is_separator) {
        Some(index) => format!("{}{}", &path[..=index], name),
        None => name.to_string(),
    }
}

/// One attachment rename planned by [`plan_filename_renames`].
struct PlannedRename {
    /// Entry the attachment belongs to.
    entry_key: String,
    /// Index of the attachment in the parsed `file` field.
    index: usize,
    /// Absolute path of the file as currently referenced.
    old_abs: PathBuf,
    /// Absolute path the file should be renamed to.
    new_abs: PathBuf,
    /// `ParsedFile::path` as it is stored now.
    old_rel_path: String,
    /// New value for `ParsedFile::path`, preserving relative vs absolute form.
    new_rel_path: String,
    /// The file is already called `citekey_N.ext`, only with another number.
    numbered: bool,
}

/// Plan the renames of entry `only`, or of every entry, in an order in which
/// each target is free by the time it is needed (`k_2` → `k_1` comes before
/// `k_3` → `k_2`). A file whose target stays occupied keeps its name and is
/// returned as a note, except when it is only numbered out of order.
fn plan_library_renames(
    database: &Database,
    only: Option<&str>,
    file_dir: &std::path::Path,
    owners: &AttachmentOwners,
) -> (Vec<PlannedRename>, Vec<String>) {
    use crate::util::persistence::same_file;
    let mut waiting = Vec::new();
    let mut skipped = Vec::new();
    for (key, entry) in &database.entries {
        if only.is_some_and(|only| only != key) {
            continue;
        }
        let Some(value) = entry.fields.get("file") else {
            continue;
        };
        let files = parse_file_field(value);
        let (plans, notes) =
            plan_filename_renames(key, &entry.citation_key, &files, file_dir, owners);
        waiting.extend(plans);
        skipped.extend(notes);
    }

    let mut ordered: Vec<PlannedRename> = Vec::new();
    let mut moved = std::collections::HashSet::new();
    let mut targets: std::collections::HashMap<PathBuf, Vec<PathBuf>> = Default::default();
    loop {
        let before = ordered.len();
        for plan in std::mem::take(&mut waiting) {
            let folded = PathBuf::from(plan.new_abs.to_string_lossy().to_lowercase());
            let taken = targets.get(&folded).is_some_and(|others| {
                others.contains(&plan.new_abs) || ignores_case(&plan.old_abs)
            });
            let free = std::fs::symlink_metadata(&plan.new_abs).is_err()
                || same_file(&plan.old_abs, &plan.new_abs)
                || moved.contains(&FileId::of(&plan.new_abs));
            if free && !taken {
                moved.insert(FileId::of(&plan.old_abs));
                targets
                    .entry(folded)
                    .or_default()
                    .push(plan.new_abs.clone());
                ordered.push(plan);
            } else {
                waiting.push(plan);
            }
        }
        if ordered.len() == before {
            break;
        }
    }
    skipped.extend(waiting.iter().filter(|p| !p.numbered).map(|p| {
        format!(
            "{} ({} already exists)",
            p.old_abs.display(),
            p.new_abs
                .file_name()
                .map(|n| n.to_string_lossy())
                .unwrap_or_default()
        )
    }));
    (ordered, skipped)
}

/// Whether the filesystem holding the existing file `path` treats names that
/// differ only in case as the same file.
fn ignores_case(path: &std::path::Path) -> bool {
    let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
        return true;
    };
    let flipped: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_lowercase() {
                c.to_ascii_uppercase()
            } else {
                c.to_ascii_lowercase()
            }
        })
        .collect();
    crate::util::persistence::same_file(path, &path.with_file_name(flipped))
}

/// Store the new path of a renamed attachment in its entry.
fn record_rename(database: &mut Database, plan: &PlannedRename) -> Option<UndoItem> {
    let entry = database.entries.get_mut(&plan.entry_key)?;
    let old_file_value = entry.fields.get("file")?.clone();
    let mut files = parse_file_field(&old_file_value);
    files.get_mut(plan.index)?.path = plan.new_rel_path.clone();
    entry
        .fields
        .insert("file".into(), serialize_file_field(&files));
    entry.dirty = true;
    Some(UndoItem::FilenamesSynced {
        entry_key: plan.entry_key.clone(),
        old_file_value,
        renames: vec![(plan.new_abs.clone(), plan.old_abs.clone())],
    })
}

/// Plan the renames needed to make an entry's attachments match its citation
/// key: one file becomes `citekey.ext`, N files become `citekey_1.ext` …
/// `citekey_N.ext`.  Attachments already correctly named are omitted.  No
/// filesystem changes are made, and [`plan_library_renames`] checks that the
/// targets are free.
///
/// Remote links (`https://…`), attachments missing from disk, folders, files that
/// another entry also references (per `owners`) and files this entry links
/// more than once are never renamed; all but the first are returned as human-readable notes so that one broken or
/// shared link cannot block a save. Save, manual `F`, bulk sync and their
/// previews all plan through here, so they agree on what is renamed.
fn plan_filename_renames(
    entry_key: &str,
    citekey: &str,
    parsed: &[crate::util::open::ParsedFile],
    file_dir: &std::path::Path,
    owners: &AttachmentOwners,
) -> (Vec<PlannedRename>, Vec<String>) {
    let multi = parsed.len() > 1;
    let safe_stem = crate::util::import::sanitize_filename_stem(citekey);
    let mut plans = Vec::new();
    let mut skipped = Vec::new();
    let absolute = |path: &str| file_dir.join(path); // an absolute path stays as it is
    let mut links: std::collections::HashMap<FileId, usize> = Default::default();
    for path in parsed.iter().map(|pf| absolute(&pf.path)) {
        if path.exists() {
            *links.entry(FileId::of(&path)).or_default() += 1;
        }
    }

    for (i, pf) in parsed.iter().enumerate() {
        let old_rel = PathBuf::from(&pf.path);
        let ext = old_rel
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("pdf")
            .to_string();

        let new_filename = if multi {
            format!("{}_{}.{}", safe_stem, i + 1, ext)
        } else {
            format!("{}.{}", safe_stem, ext)
        };

        // Already correctly named?
        if old_rel.file_name().and_then(|n| n.to_str()) == Some(&new_filename) {
            continue;
        }
        if pf.path.contains("://") {
            continue; // Remote link, not a local file.
        }

        // Resolve to absolute paths.
        let old_abs = absolute(&pf.path);
        if !old_abs.exists() {
            skipped.push(format!("{} (file not found)", old_abs.display()));
            continue;
        }
        // Renaming a folder to `citekey.pdf` would move everything in it.
        if !old_abs.is_file() {
            skipped.push(format!("{} (not a file)", old_abs.display()));
            continue;
        }
        // Each link would get its own name, but there is only one file.
        if links.get(&FileId::of(&old_abs)).is_some_and(|&n| n > 1) {
            skipped.push(format!("{} (linked more than once)", old_abs.display()));
            continue;
        }
        // A file another entry also references cannot follow this entry's
        // key without breaking the other entry: never rename it.
        let others: Vec<String> = owners
            .get(&FileId::of(&old_abs))
            .map(|keys| keys.iter().filter(|k| *k != entry_key).cloned().collect())
            .unwrap_or_default();
        if !others.is_empty() {
            skipped.push(format!(
                "{} (also used by {})",
                old_abs.display(),
                describe_owners(&others)
            ));
            continue;
        }
        let new_abs = old_abs
            .parent()
            .map(|p| p.join(&new_filename))
            .unwrap_or_else(|| file_dir.join(&new_filename));

        // New stored path: replace only the file name, preserving relative vs
        // absolute form, the subdirectory, and the original separator style
        // (JabRef files use `/`, which must not become `\` on Windows).
        let new_rel_path = replace_file_name(&pf.path, &new_filename);

        let numbered = multi
            && old_rel
                .file_stem()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_prefix(safe_stem.as_str())?.strip_prefix('_'))
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));

        plans.push(PlannedRename {
            entry_key: entry_key.to_string(),
            index: i,
            old_rel_path: pf.path.clone(),
            numbered,
            old_abs,
            new_abs,
            new_rel_path,
        });
    }

    (plans, skipped)
}
