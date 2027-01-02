// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A workspace of files on disk, as the server holds them in its file
//! table and its database, with the buffers editors opened over them.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use salsa::{Durability, Setter as _};
use tempfile::TempDir;
use vlie_core::{FileId, Language};
use vlie_lsp_editor_state::overlays::Document;
use vlie_lsp_protocol::position::Encoding;
use vlie_lsp_protocol::uri;
use vlie_salsa::{Db as _, SourceFile, VfsChange, VlieDatabase, Workspace, apply_vfs_changes};
use vlie_vfs::{FileLanguage, Vfs};

/// The protocol coordinates of version `version` of the document at `path`.
pub fn document(path: &Path, version: i32, encoding: Encoding) -> Document {
    Document {
        uri: uri::from_path(path),
        version,
        encoding,
    }
}

/// An indexed workspace and the editors' buffers.
pub struct Files {
    _dir: TempDir,
    pub root: PathBuf,
    pub db: VlieDatabase,
    pub vfs: Vfs,
}

impl Files {
    pub fn new() -> Self {
        Self::over(Vfs::new())
    }

    /// An empty workspace whose files `vfs` reads.
    pub fn over(vfs: Vfs) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let mut db = VlieDatabase::new();
        let workspace = Workspace::new(&db, Arc::from([]));
        db.set_workspace(workspace);
        Self {
            _dir: dir,
            root,
            db,
            vfs,
        }
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    /// Save `text` at `name` and index the file.
    pub fn add(&mut self, name: &str, text: &str) -> FileId {
        let path = self.path(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        let file = self.vfs.intern_file(&path, FileLanguage::Java);
        self.index(file, text);
        file
    }

    /// Another compilation view of `file`, with the same text.
    pub fn add_view(&mut self, file: FileId) -> FileId {
        let text = self.text(file).to_string();
        let view = self.vfs.add_view(file);
        self.index(view, &text);
        view
    }

    fn index(&mut self, id: FileId, text: &str) {
        let path = vlie_core::logical_path(self.vfs.file_path(self.vfs.file_of(id)));
        apply_vfs_changes(
            &mut self.db,
            &[VfsChange::create(
                id,
                Arc::from(text),
                Language::Java,
                path,
                Durability::MEDIUM,
            )],
        );
        let workspace = self.db.workspace().unwrap();
        let mut files = workspace.files(&self.db).to_vec();
        files.push(id);
        workspace.set_files(&mut self.db).to(files.into());
    }

    pub fn source(&self, file: FileId) -> SourceFile {
        self.db.lookup_file(file).unwrap()
    }

    /// The text the workspace analyzes for `file`.
    pub fn text(&self, file: FileId) -> Arc<str> {
        text_in(&self.db, file)
    }
}

/// The text `db` holds for `file`.
pub fn text_in(db: &VlieDatabase, file: FileId) -> Arc<str> {
    db.lookup_file(file).unwrap().content(db).clone()
}
