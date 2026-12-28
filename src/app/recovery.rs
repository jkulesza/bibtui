//! Keeping unsaved changes when bibtui is ended from outside.

use std::io;
use std::path::PathBuf;

use super::App;
use crate::bib::writer::{normalize_separators, write_bib_file};
use crate::util::persistence::{FileSaveIo, SaveIo};

impl App {
    /// The `n`th place for unsaved changes: `lib.bib.recovered`,
    /// `lib.bib.recovered-2`, ...
    fn recovery_path(&self, n: usize) -> PathBuf {
        let mut path = self.bib_path.clone().into_os_string();
        path.push(".recovered");
        if n > 1 {
            path.push(format!("-{n}"));
        }
        path.into()
    }

    /// Write the library with its unsaved changes next to the `.bib` file,
    /// for when the session ends without the user deciding about them.
    /// Neither the `.bib` file nor an earlier recovery file is touched.
    /// `None` if there is nothing to keep.
    pub fn write_recovery_file(&mut self) -> Option<io::Result<PathBuf>> {
        if !self.dirty || self.bib_path.as_os_str().is_empty() {
            return None;
        }
        self.sync_dirty_entries();
        normalize_separators(&mut self.database.raw_file);
        let text = write_bib_file(&self.database.raw_file);
        let mut n = 1;
        loop {
            let path = self.recovery_path(n);
            match FileSaveIo.persist_new(&path, text.as_bytes()) {
                Ok(()) => return Some(Ok(path)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && n < 100 => n += 1,
                Err(e) => return Some(Err(e)),
            }
        }
    }

    /// [`write_recovery_file`](Self::write_recovery_file), reported on stderr.
    pub fn keep_unsaved_changes(&mut self) {
        use std::io::Write;
        let message = match self.write_recovery_file() {
            None => return,
            Some(Ok(path)) => format!("unsaved changes were written to {}", path.display()),
            Some(Err(e)) => format!("unsaved changes could not be kept: {e}"),
        };
        // Not `eprintln!`, which panics if the terminal is gone.
        let _ = writeln!(io::stderr(), "bibtui: {message}");
    }

    /// What to tell the user on opening a library that has a recovery file.
    pub(super) fn recovery_notice(&self) -> Option<String> {
        let path = self.recovery_path(1);
        path.exists().then(|| {
            format!(
                "Unsaved changes from an interrupted session are in {}; delete it when no longer needed",
                path.display()
            )
        })
    }
}
