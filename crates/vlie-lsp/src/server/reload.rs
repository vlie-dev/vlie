// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Replacing the database after the project model changed.

use super::*;

impl ServerState {
    /// Replace the database with a fresh index of the workspace, keeping the
    /// open documents, after the project model changed.
    pub(crate) fn reload(&mut self) {
        // The fresh file table gives the files new ids, so a request that
        // named a file by its old id answers `ContentModified` (REQ-9817)
        // rather than run again on whichever file has that id now.
        self.internal_change();
        self.supersede_indexing();
        self.refresh.forget_declarations();
        self.workspace.watch.invalidate();
        self.workspace.membership.forget();
        let documents: Vec<_> = self
            .workspace
            .vfs
            .all_files()
            .filter(|&file| self.workspace.vfs.has_overlay(file))
            .map(|file| (self.workspace.vfs.file_path(file).to_path_buf(), file))
            .collect();
        let mut texts: Vec<(PathBuf, Arc<str>)> = Vec::with_capacity(documents.len());
        for (path, file) in documents {
            if let Some(text) = self.overlay_text(file) {
                texts.push((path, text));
            }
        }
        // Replacing the database leaves the old revision readable by its
        // snapshots, so it is cancelled before the files get new ids, and
        // no run goes on with work that names a file by its old id.
        self.before_db_mutation(Update::Reload);
        self.workspace.db.trigger_cancellation();
        self.workspace.rebuilds.reloaded();
        self.workspace.db = VlieDatabase::new();
        self.workspace.vfs = Vfs::new();
        self.workspace.project_configs.clear();
        self.workspace.working_sets.clear();
        let mut renumbered = Vec::with_capacity(texts.len());
        for (path, text) in texts {
            let language = language_of(&path);
            let file = self
                .workspace
                .vfs
                .intern_file(&path, file_language(language));
            self.workspace.vfs.set_overlay(file, text.to_string());
            if let Some(entry) = self.open.get_mut(&path) {
                renumbered.push((entry.file, file));
                entry.file = file;
            }
        }
        delivery::renumber(self, &renumbered);
        if self
            .workspace
            .vfs
            .all_files()
            .any(|file| self.workspace.vfs.has_overlay(file))
        {
            self.reapply_open_documents();
            self.open_files_parsed();
        }
        window::start_progress(self, "Indexing", Index);
    }
}
