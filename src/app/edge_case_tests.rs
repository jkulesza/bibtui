//! App-level edge cases: edits that used to be lost, block a save, or panic.

use super::*;
use crate::config::defaults::default_config;
use crossterm::event::{KeyCode, KeyModifiers};
use pretty_assertions::assert_eq;
use ratatui::{backend::TestBackend, Terminal};

/// An app on `bib` in its own directory, with save actions that would change
/// keys or make backups turned off.
fn app_with(bib: &str, configure: impl FnOnce(&mut Config)) -> (App, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap().join("lib.bib");
    std::fs::write(&path, bib).unwrap();
    let mut config = default_config();
    config.general.backup_on_save = false;
    config.save.save_action_regenerate_citekeys = false;
    config.save.sync_filenames = false;
    configure(&mut config);
    (App::new(path, config).unwrap(), dir)
}

fn on_disk(app: &App) -> String {
    std::fs::read_to_string(&app.bib_path).unwrap()
}

fn set_field(app: &mut App, key: &str, field: &str, value: &str) {
    let entry = app.database.entries.get_mut(key).unwrap();
    entry.fields.insert(field.into(), value.into());
    entry.dirty = true;
    app.recheck_dirty(key);
}

const ONE: &str = "@Article{k,\n  title = {T},\n  year  = {2020},\n}\n";

#[test]
fn type_change_survives_a_reverted_field_edit() {
    // Undoing a field edit by hand marks the entry unmodified when it matches
    // the file again; a changed entry type means it does not match.
    let (mut app, _dir) = app_with(ONE, |_| {});
    app.apply_entry_type_change("k", "Misc");
    set_field(&mut app, "k", "title", "Other");
    set_field(&mut app, "k", "title", "T");
    assert!(app.database.entries["k"].dirty);
    app.request_save(false);
    assert!(on_disk(&app).starts_with("@Misc{k,"), "{}", on_disk(&app));
}

#[test]
fn reverted_edit_of_an_entry_with_a_repeated_field_is_clean() {
    let bib = "@Article{k,\n  title = {A},\n  title = {B},\n}\n";
    let (mut app, _dir) = app_with(bib, |_| {});
    set_field(&mut app, "k", "title", "C");
    assert!(app.database.entries["k"].dirty);
    set_field(&mut app, "k", "title", "A");
    assert!(!app.database.entries["k"].dirty);
}

#[test]
fn regenerating_never_produces_an_empty_key() {
    // A template whose only token is missing from the entry.
    let (mut app, _dir) = app_with(ONE, |c| {
        c.citekey
            .templates
            .insert("article".into(), "[editor]".into());
    });
    app.handle_action(Action::RegenAllCitekeys);
    assert_eq!(app.database.entries.keys().collect::<Vec<_>>(), ["k"]);
    app.handle_action(Action::OpenDetail);
    app.handle_action(Action::RegenCitekey);
    assert_eq!(app.database.entries.keys().collect::<Vec<_>>(), ["k"]);
    let message = app.status_message.clone().unwrap_or_default();
    assert!(message.contains("empty"), "{message}");
}

#[test]
fn editing_groups_keeps_memberships_missing_from_the_tree() {
    let bib = "@Article{k,\n  title  = {T},\n  groups = {Gone, Known},\n}\n\n\
        @Comment{jabref-meta: grouping:\n0 AllEntriesGroup:;\n\
        1 StaticGroup:Known\\;0\\;1\\;\\;\\;\\;;\n}\n";
    let (mut app, _dir) = app_with(bib, |_| {});
    app.handle_action(Action::OpenDetail);
    app.handle_action(Action::EditGroups);
    app.handle_action(Action::DialogConfirm);
    let mut groups = app.database.entries["k"].group_memberships.clone();
    groups.sort();
    assert_eq!(groups, ["Gone", "Known"]);
}

#[test]
fn a_file_linked_twice_does_not_block_saving() {
    let bib = "@Article{k,\n  title = {T},\n  file  = {:a.pdf:PDF;Copy:a.pdf:PDF},\n}\n";
    let (mut app, dir) = app_with(bib, |c| c.save.sync_filenames = true);
    std::fs::write(dir.path().join("a.pdf"), "pdf").unwrap();
    set_field(&mut app, "k", "title", "Changed");
    app.dirty = true;
    let plan = app
        .prepare_save_plan(false)
        .unwrap_or_else(|e| panic!("{e}"));
    app.pending_save = Some(plan);
    assert!(app.save(), "{:?}", app.status_message);
    assert!(on_disk(&app).contains("Changed"));
    // Every link still leads to the file.
    for path in app.entry_attachment_paths("k") {
        assert!(path.exists(), "{}", path.display());
    }
}

#[test]
fn settings_import_expands_the_home_directory() {
    // Path completion offers `~/…`, so the import must accept it.
    let Some(home) = dirs::home_dir() else { return };
    let (mut app, dir) = app_with(ONE, |_| {});
    let file = dir.path().join("settings.yaml");
    std::fs::write(&file, "general:\n  yank_format: bibtex\n").unwrap();
    let relative = crate::util::open::make_relative(&home, &file);
    app.import_settings(&format!("~/{}", relative.display()));
    assert_eq!(app.config.general.yank_format, "bibtex");
}

#[test]
fn name_clusters_do_not_depend_on_hash_order() {
    let names = [
        "Kulesza, Jonathan A.",
        "Kulesza, Jonathan",
        "Kulesza, onathan A.",
        "Kulesza, nathan A.",
        "Kulesza, athan A.",
    ];
    let bib: String = names
        .iter()
        .enumerate()
        .map(|(i, n)| format!("@Misc{{k{i},\n  author = {{{n}}},\n}}\n"))
        .collect();
    let (mut app, _dir) = app_with(&bib, |_| {});
    for _ in 0..20 {
        let clusters = app.build_name_clusters();
        assert_eq!(clusters.len(), 1);
        assert_eq!(clusters[0].variants.len(), names.len());
    }
}

fn find_duplicates(app: &mut App) {
    app.handle_action(Action::FindDuplicates);
    app.wait_for_duplicate_scan();
    assert!(app.dedup_review_state.is_some());
}

/// Every screen, drawn in every small terminal: resizing a window down to
/// nothing must not crash with unsaved edits open.
#[test]
fn every_screen_renders_in_tiny_terminals() {
    let bib = "@Article{k,\n  author = {Müller, Jürgen},\n  title = {Ünïcödé title},\n  \
        month = jan,\n  file = {:a.pdf:PDF},\n}\n\n@Article{k2,\n  title = {Ünïcödé title},\n}\n";
    type Setup = (&'static str, fn(&mut App));
    let screens: &[Setup] = &[
        ("list", |_| {}),
        ("groups", |a| a.handle_action(Action::FocusGroups)),
        ("search", |a| {
            a.handle_action(Action::EnterSearch);
            a.handle_action(Action::SearchChar('ü'));
        }),
        ("command", |a| {
            a.handle_action(Action::EnterCommand);
            for c in "sort ".chars() {
                a.handle_action(Action::CommandChar(c));
            }
        }),
        ("detail", |a| a.handle_action(Action::OpenDetail)),
        ("editor", |a| {
            a.handle_action(Action::OpenDetail);
            a.field_editor_state = Some(FieldEditorState::new("title", "Ünïcödé title"));
            a.mode = InputMode::Editing;
        }),
        ("month editor", |a| {
            a.handle_action(Action::OpenDetail);
            a.field_editor_state = Some(FieldEditorState::new("month", "jan"));
            a.mode = InputMode::Editing;
        }),
        ("type picker", |a| a.handle_action(Action::AddEntry)),
        ("confirm", |a| a.handle_action(Action::DeleteEntry)),
        ("help", |a| a.handle_action(Action::ShowHelp)),
        ("settings", |a| a.handle_action(Action::EnterSettings)),
        ("citekey template", |a| {
            a.handle_action(Action::EnterSettings);
            a.field_editor_state = Some(FieldEditorState::new("article", "[auth]é"));
            a.pending_action = Some(PendingAction::EditSetting {
                setting_id: "citekey.template.article".into(),
            });
            a.mode = InputMode::Editing;
        }),
        ("duplicates", find_duplicates),
        ("merge", |a| {
            find_duplicates(a);
            a.handle_action(Action::DedupReconcile);
            assert!(a.dedup_merge_state.is_some());
        }),
        ("citation", |a| a.handle_action(Action::ShowCitationPreview)),
        ("validate", |a| a.handle_action(Action::Validate)),
        ("names", |a| a.handle_action(Action::DisambiguateNames)),
    ];
    let mut failures = Vec::new();
    for (name, setup) in screens {
        let (mut app, _dir) = app_with(bib, |_| {});
        setup(&mut app);
        for width in [1, 2, 3, 4, 5, 6, 8, 12, 20, 40] {
            for height in 1..=12 {
                let drawn = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
                    terminal.draw(|f| app.render(f)).unwrap();
                }));
                if drawn.is_err() {
                    failures.push(format!("{name} {width}x{height}"));
                }
            }
        }
    }
    assert!(failures.is_empty(), "panicked: {}", failures.join(", "));
}

#[test]
fn a_linked_folder_is_never_renamed() {
    let bib = "@Article{k,\n  title = {T},\n  file  = {:papers:PDF},\n}\n";
    let (mut app, dir) = app_with(bib, |c| c.save.sync_filenames = true);
    std::fs::create_dir(dir.path().join("papers")).unwrap();
    app.detail_entry_key = Some("k".into());
    app.sync_entry_filename();
    let status = app.status_message.clone().unwrap();
    assert!(status.contains("papers (not a file)"), "{status}");
    assert!(app.compute_sync_renames(true).is_empty());
    assert!(app.save(), "{:?}", app.status_message);
    assert!(dir.path().join("papers").is_dir());
    assert!(on_disk(&app).contains(":papers:PDF"));
}

/// `bib` with `sync_filenames` on and files whose contents are their names.
fn app_with_files(bib: &str, names: &[&str]) -> (App, tempfile::TempDir) {
    let (app, dir) = app_with(bib, |c| c.save.sync_filenames = true);
    for name in names {
        std::fs::write(dir.path().join(name), name).unwrap();
    }
    (app, dir)
}

/// The contents of each of the entry's attachments, in order.
fn attachments(app: &App, key: &str) -> Vec<String> {
    app.entry_attachment_paths(key)
        .iter()
        .map(|p| std::fs::read_to_string(p).unwrap())
        .collect()
}

#[test]
fn removing_the_first_attachment_does_not_block_saving() {
    let bib = "@Misc{k,\n  file = {:k_2.pdf:PDF;:k_3.pdf:PDF},\n}\n";
    // The removed attachment's file is still there: the others keep their names.
    let (mut app, _dir) = app_with_files(bib, &["k_1.pdf", "k_2.pdf", "k_3.pdf"]);
    assert!(app.save(), "{:?}", app.status_message);
    assert_eq!(attachments(&app, "k"), ["k_2.pdf", "k_3.pdf"]);
    let status = app.status_message.clone().unwrap();
    assert!(!status.contains("not renamed"), "{status}");
    // It was deleted: the others move up, one after the other.
    let (mut app, dir) = app_with_files(bib, &["k_2.pdf", "k_3.pdf"]);
    assert!(app.save(), "{:?}", app.status_message);
    assert_eq!(
        app.database.entries["k"].fields["file"],
        ":k_1.pdf:PDF;:k_2.pdf:PDF"
    );
    assert_eq!(attachments(&app, "k"), ["k_2.pdf", "k_3.pdf"]);
    assert!(!dir.path().join("k_3.pdf").exists());
    app.undo();
    assert_eq!(
        app.database.entries["k"].fields["file"],
        ":k_2.pdf:PDF;:k_3.pdf:PDF"
    );
    assert_eq!(attachments(&app, "k"), ["k_2.pdf", "k_3.pdf"]);
}

#[test]
fn an_occupied_attachment_name_does_not_block_saving() {
    let bib = "@Misc{k,\n  file = {:a.pdf:PDF},\n}\n";
    let (mut app, _dir) = app_with_files(bib, &["a.pdf", "k.pdf"]);
    assert!(app.save(), "{:?}", app.status_message);
    let status = app.status_message.clone().unwrap();
    assert!(status.contains("a.pdf (k.pdf already exists)"), "{status}");
    assert_eq!(attachments(&app, "k"), ["a.pdf"]);
}

#[test]
fn an_attachment_can_take_a_name_another_entry_gives_up() {
    let bib = "@Misc{a,\n  file = {:b.pdf:PDF},\n}\n@Misc{b,\n  file = {:x.pdf:PDF},\n}\n@Misc{c,\n  file = {:a.pdf:PDF},\n}\n";
    let (mut app, _dir) = app_with_files(bib, &["a.pdf", "b.pdf", "x.pdf"]);
    assert!(app.save(), "{:?}", app.status_message);
    for (key, contents) in [("a", "b.pdf"), ("b", "x.pdf"), ("c", "a.pdf")] {
        assert_eq!(
            app.database.entries[key].fields["file"],
            format!(":{key}.pdf:PDF")
        );
        assert_eq!(attachments(&app, key), [contents]);
    }
    app.undo();
    assert_eq!(attachments(&app, "a"), ["b.pdf"]);
    assert_eq!(app.database.entries["b"].fields["file"], ":x.pdf:PDF");
}

#[test]
fn keys_differing_only_in_case_do_not_block_saving() {
    let bib = "@Misc{Foo,\n  file = {:x.pdf:PDF},\n}\n@Misc{foo,\n  file = {:y.pdf:PDF},\n}\n";
    let (mut app, _dir) = app_with_files(bib, &["x.pdf", "y.pdf"]);
    assert!(app.save(), "{:?}", app.status_message);
    assert_eq!(attachments(&app, "Foo"), ["x.pdf"]);
    assert_eq!(attachments(&app, "foo"), ["y.pdf"]);
}

#[test]
fn an_import_with_unbalanced_braces_can_be_saved() {
    let (mut app, _dir) = app_with(ONE, |_| {});
    let fields = [
        ("title", "On }{ Sets"),
        ("abstract", "Let {x be"),
        ("year", "2001"),
    ]
    .map(|(name, value)| (name.to_string(), value.to_string()));
    let key = app.insert_imported_entry(crate::util::import::ImportedEntry::new(
        "article",
        fields.into_iter().collect(),
    ));
    assert_eq!(app.database.entries[&key].fields["abstract"], "Let x be");
    assert!(app.save(), "{:?}", app.status_message);
}

#[test]
fn a_new_library_cannot_take_over_an_existing_file() {
    let (existing, _dir) = app_with(ONE, |_| {});
    let path = existing.bib_path.clone();
    let mut app = App::new_empty(default_config()).unwrap();
    // The `.bib` extension is added before the check.
    let typed = path.with_extension("").display().to_string();
    app.field_editor_state.as_mut().unwrap().value = typed;
    app.handle_action(Action::ConfirmEdit);
    let status = app.status_message.clone().unwrap();
    assert!(status.contains("already exists"), "{status}");
    assert_eq!(app.mode, InputMode::Editing);
    assert!(matches!(app.pending_action, Some(PendingAction::NewFile)));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), ONE);
    // Another name still works.
    let new = path.with_file_name("new.bib");
    app.field_editor_state.as_mut().unwrap().value = new.display().to_string();
    app.handle_action(Action::ConfirmEdit);
    assert_eq!(app.mode, InputMode::Normal);
    assert!(new.exists());
}

#[test]
fn group_names_with_braces_are_refused() {
    // They broke the comment that holds the group tree, so it was gone on reload.
    for name in ["Open{Group", "Close}Group"] {
        let (mut app, _dir) = app_with(ONE, |_| {});
        app.handle_action(Action::FocusGroups);
        app.pending_action = Some(PendingAction::AddGroup {
            parent_path: vec![],
        });
        app.field_editor_state = Some(FieldEditorState::for_path("Group", name));
        app.handle_action(Action::ConfirmEdit);
        let status = app.status_message.clone().unwrap();
        assert!(status.contains("cannot contain"), "{status}");
        assert!(app.database.groups.root.children.is_empty());
    }
}

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        app.handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }
}

/// Open the detail view on `key`'s field `field`.
fn open_field(app: &mut App, key: &str, field: &str) {
    use crate::tui::components::entry_detail::DisplayItem;
    let index = app.sorted_keys.iter().position(|k| k == key).unwrap();
    app.handle_action(Action::MoveToTop);
    for _ in 0..index {
        app.handle_action(Action::MoveDown);
    }
    app.handle_action(Action::OpenDetail);
    let detail = app.detail_state.as_mut().unwrap();
    let row = detail
        .display_fields
        .iter()
        .position(|item| matches!(item, DisplayItem::Field { name, .. } if name == field))
        .unwrap();
    detail.select(row);
}

#[test]
fn tab_completes_values_that_differ_in_case() {
    let bib = "@Misc{a,\n  publisher = {Elsevier},\n}\n@Misc{b,\n  publisher = {elsevier Science},\n}\n@Misc{c,\n  publisher = {Z},\n}\n";
    let (mut app, _dir) = app_with(bib, |_| {});
    open_field(&mut app, "c", "publisher");
    app.handle_action(Action::EditField);
    let editor = app.field_editor_state.as_mut().unwrap();
    editor.clear_value();
    editor.editing_mode = EditingMode::Insert;
    press(&mut app, "els");
    app.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
    assert_eq!(app.field_editor_state.as_ref().unwrap().value, "Elsevier");
    app.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
    assert_eq!(
        app.field_editor_state.as_ref().unwrap().value,
        "elsevier Science"
    );
}

struct NoOpener;
impl crate::util::open::Opener for NoOpener {
    fn open_path(&self, _: &std::path::Path) -> Result<()> {
        Ok(())
    }
    fn open_url(&self, _: &str) -> Result<()> {
        Ok(())
    }
}

#[test]
fn picking_a_file_or_link_returns_to_the_detail_view() {
    let bib = "@Misc{k,\n  title = {T},\n  doi = {10.1/x},\n  url = {http://example.invalid/},\n  file = {:a.pdf:PDF;:b.pdf:PDF},\n}\n";
    for picker in ["o", "w"] {
        let (mut app, _dir) = app_with(bib, |_| {});
        app.opener = Box::new(NoOpener);
        // From the list the list is active again; from the detail view, that.
        press(&mut app, picker);
        assert_eq!(app.mode, InputMode::Dialog);
        app.handle_action(Action::DialogConfirm);
        assert_eq!(app.mode, InputMode::Normal, "{picker}");
        open_field(&mut app, "k", "title");
        press(&mut app, picker);
        app.handle_action(Action::DialogConfirm);
        assert_eq!(app.mode, InputMode::Detail, "{picker}");
        // The same keys must not delete the entry behind it.
        press(&mut app, "d");
        assert!(!app.database.entries["k"].fields.contains_key("title"));
    }
}

fn press_ctrl(app: &mut App, c: char) {
    app.handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL));
}

#[test]
fn ctrl_does_not_run_the_command_of_the_plain_key() {
    let (mut app, _dir) = app_with(ONE, |_| {});
    press_ctrl(&mut app, 'd');
    press_ctrl(&mut app, 'd');
    press(&mut app, "d");
    assert_eq!(app.mode, InputMode::Normal);
    open_field(&mut app, "k", "title");
    press_ctrl(&mut app, 'd');
    press_ctrl(&mut app, 'c');
    assert_eq!(app.database.entries["k"].fields["title"], "T");
    app.handle_action(Action::EditField);
    app.field_editor_state.as_mut().unwrap().editing_mode = EditingMode::Insert;
    press_ctrl(&mut app, 'k');
    // AltGr arrives as Ctrl and Alt on Windows and does type.
    app.handle_key(KeyEvent::new(
        KeyCode::Char('@'),
        KeyModifiers::CONTROL | KeyModifiers::ALT,
    ));
    assert_eq!(app.field_editor_state.as_ref().unwrap().value, "@T");
    press_ctrl(&mut app, 'u');
    assert_eq!(app.field_editor_state.as_ref().unwrap().value, "T");
}

#[test]
fn a_completed_key_sequence_is_not_part_of_the_next() {
    let bib = "@Misc{k,\n  note = {abc def ghi},\n}\n";
    let (mut app, _dir) = app_with(bib, |_| {});
    open_field(&mut app, "k", "note");
    app.handle_action(Action::EditField);
    press(&mut app, "0fdw");
    let editor = app.field_editor_state.as_ref().unwrap();
    assert_eq!((editor.value.as_str(), editor.cursor), ("abc def ghi", 8));
    // Sequences themselves still work, also one after the other.
    press(&mut app, "0dwdtg");
    assert_eq!(app.field_editor_state.as_ref().unwrap().value, "ghi");
}

#[test]
fn keys_can_be_unbound_and_capitals_bound() {
    let bib = "@Misc{a,\n  title = {A},\n}\n@Misc{b,\n  title = {B},\n}\n";
    let (mut app, _dir) = app_with(bib, |c| {
        let bindings = [("j", "None"), ("G", "AddEntry")];
        c.keybindings.insert(
            "normal".into(),
            bindings.map(|(k, a)| (k.into(), a.into())).into(),
        );
    });
    press(&mut app, "j");
    assert_eq!(app.entry_list_state.selected(), 0);
    press(&mut app, "g");
    assert_eq!(app.mode, InputMode::Normal);
    // A terminal may or may not report Shift with a capital letter.
    for modifiers in [KeyModifiers::NONE, KeyModifiers::SHIFT] {
        app.handle_key(KeyEvent::new(KeyCode::Char('G'), modifiers));
        assert_eq!(app.mode, InputMode::Dialog);
        app.handle_action(Action::DialogCancel);
    }
}

#[test]
fn a_repaired_duplicate_key_is_saved_after_an_undo() {
    let bib = "@Misc{a,\n  title = {One},\n}\n\n@Misc{a,\n  title = {Two},\n}\n";
    let (mut app, _dir) = app_with(bib, |_| {});
    let edit = |app: &mut App, key: &str, value: &str| {
        open_field(app, key, "title");
        app.handle_action(Action::EditField);
        app.field_editor_state.as_mut().unwrap().value = value.into();
        // Keep the key: the test is about the one given while loading.
        app.config
            .citekey
            .templates
            .insert("misc".into(), key.to_string());
        app.handle_action(Action::ConfirmEdit);
        app.handle_action(Action::CloseDetail);
    };
    edit(&mut app, "a_dup2", "X");
    app.undo();
    for value in ["Y", "Z"] {
        edit(&mut app, "a", value);
        assert!(app.save(), "{:?}", app.status_message);
        assert!(on_disk(&app).contains("a_dup2"), "{}", on_disk(&app));
    }
}

#[test]
fn a_read_only_library_is_only_written_on_request() {
    let (mut app, _dir) = app_with(ONE, |c| c.general.backup_on_save = true);
    let mut permissions = std::fs::metadata(&app.bib_path).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&app.bib_path, permissions).unwrap();
    set_field(&mut app, "k", "title", "A");
    app.request_save(false);
    let status = app.status_message.clone().unwrap();
    assert!(status.contains("read-only; use :w!"), "{status}");
    assert_eq!(on_disk(&app), ONE);
    // The backup must not be read-only too, or the second save would fail.
    for title in ["B", "C"] {
        set_field(&mut app, "k", "title", title);
        app.request_save_with(false, true);
        assert!(!app.dirty, "{:?}", app.status_message);
        assert!(on_disk(&app).contains(&format!("{{{title}}}")));
    }
}

#[test]
fn moving_on_from_an_invalid_value_keeps_the_draft() {
    let bib = "@Misc{k,\n  note = {a},\n  title = {T},\n  year = {2020},\n}\n";
    for action in [Action::EditConfirmAndMoveDown, Action::EditConfirmAndMoveUp] {
        let (mut app, _dir) = app_with(bib, |_| {});
        open_field(&mut app, "k", "title");
        app.handle_action(Action::EditField);
        app.field_editor_state.as_mut().unwrap().value = "Draft {".into();
        app.handle_action(action.clone());
        let editor = app.field_editor_state.as_mut().unwrap();
        assert_eq!((&*editor.field_name, &*editor.value), ("title", "Draft {"));
        editor.value = "Draft".into();
        app.handle_action(action);
        let editor = app.field_editor_state.as_ref().unwrap();
        assert_ne!(editor.field_name, "title");
        assert!(app
            .database
            .entries
            .values()
            .any(|e| e.fields["title"] == "Draft"));
    }
}

#[test]
fn an_edited_journal_replaces_the_full_name() {
    let bib = "@Article{k,\n  journal = {Nuclear Technology},\n  journal_full = {Nuclear Technology},\n}\n";
    let (mut app, _dir) = app_with(bib, |c| c.save.save_action_abbreviate_journal = true);
    set_field(&mut app, "k", "journal", "Physical Review Letters");
    assert!(app.save(), "{:?}", app.status_message);
    let fields = &app.database.entries["k"].fields;
    assert_eq!(fields["journal_full"], "Physical Review Letters");
    assert_eq!(fields["journal_abbrev"], "Phys. Rev. Lett.");
    assert_ne!(fields["journal"], "Nuclear Technology");
    // An abbreviation of the same journal does not replace the full name.
    set_field(&mut app, "k", "journal", "Phys. Rev. Lett.");
    assert!(app.save(), "{:?}", app.status_message);
    let fields = &app.database.entries["k"].fields;
    assert_eq!(fields["journal_full"], "Physical Review Letters");
}

#[test]
fn a_temporary_sort_stays_out_of_the_settings() {
    let bib = "@Misc{k,\n  title = {T},\n}\n\n@Comment{jabref-meta: bibtui.display.default_sort.field:\n\"title\";\n}\n";
    let (mut app, _dir) = app_with(bib, |_| {});
    app.command_palette_state.input = "sort year".into();
    app.execute_command();
    app.handle_action(Action::EnterSettings);
    app.config.display.show_braces = !app.config.display.show_braces;
    app.commit_settings_edit();
    app.handle_action(Action::ExitSettings);
    assert_eq!(app.sort.field, "year");
    assert_eq!(app.config.display.default_sort.field, "title");
    app.dirty = true;
    assert!(app.save());
    assert!(on_disk(&app).contains("\"title\";"), "{}", on_disk(&app));
    // Esc goes back to the default, including one just set.
    app.config.display.default_sort.field = "author".into();
    app.commit_settings_edit();
    assert_eq!(app.sort.field, "author");
    app.command_palette_state.input = "sort year".into();
    app.execute_command();
    app.handle_action(Action::ResetSort);
    assert_eq!(app.sort.field, "author");
}

#[test]
fn a_file_with_windows_line_breaks_keeps_them() {
    let bib =
        "@Misc{a,\n  title = {A},\n}\n\n@Misc{b,\n  title = {B\n    C},\n}\n".replace('\n', "\r\n");
    let (mut app, _dir) = app_with(&bib, |c| c.save.entry_sort_order = "citation_key".into());
    set_field(&mut app, "a", "title", "Changed");
    app.handle_action(Action::MoveToTop);
    app.handle_action(Action::DuplicateEntry);
    app.pending_action = Some(PendingAction::AddGroup {
        parent_path: vec![],
    });
    app.field_editor_state = Some(FieldEditorState::for_path("Group", "New"));
    app.handle_action(Action::ConfirmEdit);
    assert!(app.save(), "{:?}", app.status_message);
    let text = on_disk(&app);
    assert!(text.contains("Changed") && text.contains("StaticGroup:New"));
    assert_eq!(
        text.matches('\n').count(),
        text.matches("\r\n").count(),
        "{text:?}"
    );
}

#[test]
fn a_duplicated_entry_keeps_its_string_references() {
    let bib = "@String{nse = {Nucl. Sci. & Eng.}}\n\n@Article{k,\n  journal = nse,\n  title = \"T\" # { U},\n  year = {2020},\n}\n";
    let (mut app, _dir) = app_with(bib, |_| {});
    app.handle_action(Action::DuplicateEntry);
    set_field(&mut app, "k_copy", "title", "Other");
    assert!(app.save(), "{:?}", app.status_message);
    let text = on_disk(&app);
    let copy = &text[text.find("@Article{k_copy").unwrap()..];
    assert!(copy.contains("= nse,"), "{text}");
    assert!(copy.contains("{Other}"), "{text}");
}

#[test]
fn renaming_a_key_updates_every_field_that_refers_to_it() {
    let bib = "@Misc{old,\n  title = {T},\n}\n@Misc{k,\n  xref = {old},\n  related = {older, old},\n  note = {old},\n}\n";
    let (mut app, _dir) = app_with(bib, |_| {});
    let mapping = std::collections::HashMap::from([("old".to_string(), "new".to_string())]);
    let undo = app.update_key_references(&mapping);
    assert_eq!(undo.len(), 2);
    let fields = &app.database.entries["k"].fields;
    assert_eq!(fields["xref"], "new");
    assert_eq!(fields["related"], "older, new");
    assert_eq!(fields["note"], "old");
}

#[test]
fn renaming_a_group_of_an_unmodelled_type_is_saved() {
    let bib = "@Misc{k,\n  title = {T},\n}\n\n@Comment{jabref-meta: grouping:\n0 AllEntriesGroup:;\n1 SearchGroup:Old\\;0\\;title=x\\;0\\;0\\;1\\;\\;\\;\\;;\n}\n";
    let (mut app, _dir) = app_with(bib, |_| {});
    app.finish_rename_group(&[0], "New".into());
    assert!(app.save(), "{:?}", app.status_message);
    let text = on_disk(&app);
    assert!(
        text.contains("1 SearchGroup:New\\;0\\;title=x\\;0"),
        "{text}"
    );
}

#[test]
fn a_windows_1252_file_opens_and_is_saved_as_utf8() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap().join("lib.bib");
    let bib = b"% Encoding: Cp1252\n\n@Misc{k,\n  author = {M\xfcller},\n}\n";
    std::fs::write(&path, bib).unwrap();
    let mut config = default_config();
    config.general.backup_on_save = false;
    config.save.save_action_regenerate_citekeys = false;
    let mut app = App::new(path.clone(), config).unwrap();
    assert!(app.status_message.as_deref().unwrap().contains("UTF-8"));
    assert_eq!(app.database.entries["k"].fields["author"], "Müller");
    // Opening alone changes nothing.
    assert_eq!(std::fs::read(&path).unwrap(), bib);
    set_field(&mut app, "k", "title", "T");
    assert!(app.save(), "{:?}", app.status_message);
    let text = on_disk(&app);
    assert!(text.starts_with("% Encoding: UTF-8\n"), "{text}");
    assert!(text.contains(r#"{M{\"u}ller}"#), "{text}");
}

#[test]
fn unsaved_changes_are_kept_when_the_session_is_interrupted() {
    let (mut app, _dir) = app_with(ONE, |_| {});
    assert!(app.write_recovery_file().is_none());
    set_field(&mut app, "k", "title", "Changed");
    app.dirty = true;
    let first = app.write_recovery_file().unwrap().unwrap();
    let second = app.write_recovery_file().unwrap().unwrap();
    assert!(first.ends_with("lib.bib.recovered"));
    assert!(second.ends_with("lib.bib.recovered-2"));
    assert!(std::fs::read_to_string(&first).unwrap().contains("Changed"));
    assert_eq!(on_disk(&app), ONE);
    let reopened = App::new(app.bib_path.clone(), default_config()).unwrap();
    let message = reopened.status_message.unwrap();
    assert!(message.contains("lib.bib.recovered"), "{message}");
}
