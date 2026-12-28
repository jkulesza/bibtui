//! App-level edge cases: edits that used to be lost, block a save, or panic.

use super::*;
use crate::config::defaults::default_config;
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
