//! App-level edge cases: edits that used to be lost, block a save, or panic.

use super::*;
use crate::config::defaults::default_config;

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

fn set_field(app: &mut App, key: &str, field: &str, value: &str) {
    let entry = app.database.entries.get_mut(key).unwrap();
    entry.fields.insert(field.into(), value.into());
    entry.dirty = true;
    app.recheck_dirty(key);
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
