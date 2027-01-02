// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The revision a finite workspace read selects between the editors' text
//! and the saved text (REQ-0767, REQ-1031), tested in memory through the
//! injectable [`SavedFileReader`] port.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use salsa::{Durability, Setter as _};
use vlie_core::{FileId, Language};
use vlie_diagnostics::Severity;
use vlie_lsp_editor_state::overlays::Overlays;
use vlie_lsp_editor_state::read_selection::{SelectedWorkspace, select_with};
use vlie_lsp_protocol::position::Encoding;
use vlie_lsp_protocol::text_source::TextSource::{self, Disk, Overlay};
use vlie_salsa::{
    Db as _, DiagnosticsConfig, VfsChange, VlieDatabase, Workspace, apply_vfs_changes,
};
use vlie_test_mocks::lsp_ports::CountingSavedFileReader;
use vlie_vfs::{FileLanguage, Vfs};

use crate::support::{document, text_in};

const SAVED: &str = "class A {}";
const BUFFER: &str = "class A { int unsaved; }";

struct MemoryFiles {
    root: PathBuf,
    db: VlieDatabase,
    vfs: Vfs,
    overlays: Overlays,
    saved: CountingSavedFileReader,
}

impl MemoryFiles {
    fn new() -> Self {
        Self::over(Vfs::new())
    }

    fn over(vfs: Vfs) -> Self {
        let mut db = VlieDatabase::new();
        let workspace = Workspace::new(&db, Arc::from([]));
        db.set_workspace(workspace);
        Self {
            root: PathBuf::from("/virtual/w"),
            db,
            vfs,
            overlays: Overlays::default(),
            saved: CountingSavedFileReader::new(),
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    fn add(&mut self, name: &str, text: &str) -> FileId {
        let path = self.path(name);
        self.saved.set_saved(&path, text);
        let file = self.vfs.intern_file(&path, FileLanguage::Java);
        self.index(file, text);
        file
    }

    fn add_view(&mut self, file: FileId) -> FileId {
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

    fn edit(&mut self, connection: u64, file: FileId, text: &str) {
        let path = self.vfs.file_path(file).to_path_buf();
        let doc = document(&path, 1, Encoding::Utf16);
        self.overlays.set(connection, path, Arc::from(text), doc);
        self.show(file, text);
    }

    fn show(&mut self, file: FileId, text: &str) {
        assert!(self.vfs.set_overlay(file, text));
        let changes: Vec<_> = self
            .vfs
            .ids_of(file)
            .into_iter()
            .map(|id| VfsChange::modify(id, Arc::from(text), Durability::LOW))
            .collect();
        apply_vfs_changes(&mut self.db, &changes);
    }

    fn text(&self, file: FileId) -> Arc<str> {
        text_in(&self.db, file)
    }
}

/// What a read of `source` with no other wishes selects through the mock port.
fn read(files: &MemoryFiles, source: TextSource) -> SelectedWorkspace {
    select_with(
        &files.db,
        &files.vfs,
        &files.overlays,
        source,
        None,
        false,
        &files.saved,
    )
    .unwrap_or_else(|error| panic!("{}: {}", error.path.display(), error.error))
}

/// The files a selection analyzes, in the order of their ids.
fn members(selected: &SelectedWorkspace) -> Vec<FileId> {
    let workspace = selected.db.workspace().unwrap();
    let mut files = workspace.files(&selected.db).to_vec();
    files.sort();
    files
}

fn opened(text: &str) -> (MemoryFiles, FileId, PathBuf) {
    let mut files = MemoryFiles::new();
    let file = files.add("A.java", SAVED);
    files.edit(1, file, text);
    let path = files.path("A.java");
    (files, file, path)
}

/// A read that changes no input answers from the warm queries of the
/// workspace, which a private copy would compute again.
#[test]
fn a_read_of_the_shown_text_shares_the_workspaces_storage() {
    for (case, text, unsaved) in [("unsaved", BUFFER, true), ("saved", SAVED, false)] {
        let (files, file, path) = opened(text);
        let selected = read(&files, Overlay);
        assert!(!selected.private, "{case}");
        assert_eq!(files.db.outstanding_snapshots(), 1, "{case}");
        assert_eq!(&*text_in(&selected.db, file), text, "{case}");
        assert_eq!(files.saved.reads_of(&path), 1, "{case}");
        let expected = if unsaved { vec![path] } else { Vec::new() };
        assert_eq!(selected.unsaved, expected, "{case}");
    }
}

#[test]
fn a_disk_read_gives_every_view_the_saved_text() {
    let (mut files, file, path) = opened(BUFFER);
    let view = files.add_view(file);
    let closed = files.add("B.java", "class B {}");
    let selected = read(&files, Disk);
    assert!(selected.private);
    assert_eq!(files.saved.reads_of(&path), 1);
    assert_eq!(files.saved.reads_of(&files.path("B.java")), 0);
    assert_eq!(selected.unsaved, [path]);
    for id in [file, view] {
        assert_eq!(&*text_in(&selected.db, id), SAVED, "{id}");
        assert_eq!(&*files.text(id), BUFFER, "the editor's revision of {id}");
    }
    assert_eq!(&*text_in(&selected.db, closed), "class B {}");
    assert_eq!(members(&selected), [file, view, closed]);
    assert!(files.vfs.has_overlay(file));
}

/// A writer waits for every reader of its storage, so a read of its own
/// inputs must hold none of it.
#[test]
fn a_private_read_does_not_hold_up_the_writer() {
    let (mut files, file, _) = opened(BUFFER);
    for (case, source, floor, force) in [
        ("disk", Disk, None, false),
        ("a severity floor", Overlay, Some(Severity::Error), false),
        ("asked for", Overlay, None, true),
    ] {
        let selected = select_with(
            &files.db,
            &files.vfs,
            &files.overlays,
            source,
            floor,
            force,
            &files.saved,
        )
        .ok()
        .unwrap();
        assert!(selected.private, "{case}");
        assert_eq!(files.db.outstanding_snapshots(), 0, "{case}");
        let before = text_in(&selected.db, file);
        let written = format!("class A {{}} // {case}");
        apply_vfs_changes(
            &mut files.db,
            &[VfsChange::modify(
                file,
                written.as_str().into(),
                Durability::LOW,
            )],
        );
        assert_eq!(text_in(&selected.db, file), before, "{case}");
        assert_eq!(&*files.text(file), written, "{case}");
        files.show(file, BUFFER);
    }
}

/// A file that exists only in an editor has no saved text, so a disk read
/// analyzes the workspace without it. Its directory may be gone as well.
#[test]
fn a_disk_read_leaves_out_a_file_that_is_not_on_disk() {
    for (case, err_kind) in [
        ("not found", io::ErrorKind::NotFound),
        ("replaced parent", io::ErrorKind::NotADirectory),
    ] {
        let mut files = MemoryFiles::new();
        let file = files.add("p/A.java", SAVED);
        let view = files.add_view(file);
        let other = files.add("B.java", "class B {}");
        files.edit(1, file, BUFFER);
        let path = files.path("p/A.java");
        files.saved.remove_saved(&path);
        files.saved.fail_path(&path, err_kind);

        let disk = read(&files, Disk);
        assert_eq!(members(&disk), [other], "{case}");
        assert_eq!(&*text_in(&disk.db, file), "", "{case}");
        assert_eq!(disk.unsaved, std::slice::from_ref(&path), "{case}");

        let overlay = read(&files, Overlay);
        assert_eq!(members(&overlay), [file, view, other], "{case}");
        assert_eq!(&*text_in(&overlay.db, file), BUFFER, "{case}");
        assert_eq!(overlay.unsaved, [path], "{case}");
    }
}

/// An error other than absence says nothing about the saved text: a disk
/// read can't answer, and a read of the editor's text doesn't need it.
#[test]
fn an_unreadable_saved_text_fails_only_a_disk_read() {
    let (files, file, path) = opened(BUFFER);
    files.saved.fail_path(&path, io::ErrorKind::IsADirectory);
    let Err(failure) = select_with(
        &files.db,
        &files.vfs,
        &files.overlays,
        Disk,
        None,
        false,
        &files.saved,
    ) else {
        panic!("a directory was read as a source");
    };
    assert_eq!(failure.path, path);
    assert!(
        !vlie_vfs::is_confirmed_absent(failure.error.kind()),
        "{}",
        failure.error
    );
    let overlay = read(&files, Overlay);
    assert!(!overlay.private);
    assert_eq!(overlay.unsaved, [path], "it may differ from the disk");
    assert_eq!(&*text_in(&overlay.db, file), BUFFER);
}

/// When one editor saves, its buffer is no longer the unsaved one, so a read
/// takes the text another editor still holds unsaved.
#[test]
fn a_save_by_one_editor_selects_the_other_editors_unsaved_text() {
    let mut files = MemoryFiles::new();
    let file = files.add("A.java", SAVED);
    let view = files.add_view(file);
    files.edit(1, file, "class A { int first; }");
    files.edit(2, file, "class A { int second; }");
    let path = files.path("A.java");
    files.saved.set_saved(&path, "class A { int second; }");

    let overlay = read(&files, Overlay);
    assert!(overlay.private, "the workspace shows the other text");
    for id in [file, view] {
        assert_eq!(&*text_in(&overlay.db, id), "class A { int first; }");
        assert_eq!(&*files.text(id), "class A { int second; }");
    }
    assert_eq!(&*overlay.vfs.content(file), "class A { int first; }");
    assert_eq!(&*files.vfs.content(file), "class A { int second; }");
    assert_eq!(overlay.unsaved, std::slice::from_ref(&path));

    let disk = read(&files, Disk);
    assert_eq!(&*text_in(&disk.db, file), "class A { int second; }");
    assert_eq!(disk.unsaved, [path], "the first editor didn't save");
}

/// The file table can hold an editor's text before the connection's buffer
/// is recorded; the workspace's own text then stands.
#[test]
fn a_shown_text_without_a_buffer_is_kept() {
    let mut files = MemoryFiles::new();
    let file = files.add("A.java", SAVED);
    files.show(file, BUFFER);
    let selected = read(&files, Overlay);
    assert!(!selected.private);
    assert_eq!(&*text_in(&selected.db, file), BUFFER);
    assert_eq!(selected.unsaved, [files.path("A.java")]);
}

/// REQ-8271: a saved file with bytes its encoding can't map never equals an
/// editor's text, even one that spells the decoded characters.
#[test]
fn a_disk_read_reports_undecodable_bytes_an_equal_buffer_hides() {
    let mut files = MemoryFiles::new();
    let file = files.add("A.java", SAVED);
    let path = files.path("A.java");
    files.saved.set_saved_bytes(&path, b"// \xff".to_vec());
    files.edit(1, file, "// \u{fffd}");
    let undecodable = |selected: &SelectedWorkspace| {
        let source = selected.db.lookup_file(file).unwrap();
        source
            .raw_undecodable(&selected.db)
            .as_ref()
            .map(|record| record.sequences.len())
    };
    let disk = read(&files, Disk);
    assert_eq!(&*text_in(&disk.db, file), "// \u{fffd}");
    assert_eq!(undecodable(&disk), Some(1));
    assert_eq!(disk.unsaved, std::slice::from_ref(&path));
    let overlay = read(&files, Overlay);
    assert_eq!(undecodable(&overlay), None);
    assert_eq!(overlay.unsaved, [path]);
}

/// A saved file over the size limit stays in the workspace without a text
/// (REQ-1089), and an editor's text, an empty one too, differs from it.
#[test]
fn a_file_over_the_size_limit_reads_as_empty_and_unsaved() {
    for text in [BUFFER, ""] {
        let mut files = MemoryFiles::over(Vfs::new().with_max_file_size(32));
        let file = files.add("A.java", SAVED);
        files.edit(1, file, text);
        let path = files.path("A.java");
        files.saved.set_saved(&path, " ".repeat(33));
        let disk = read(&files, Disk);
        assert_eq!(&*text_in(&disk.db, file), "", "{text:?}");
        assert_eq!(members(&disk), [file], "{text:?}");
        assert_eq!(disk.unsaved, std::slice::from_ref(&path), "{text:?}");
        let overlay = read(&files, Overlay);
        assert_eq!(&*text_in(&overlay.db, file), text);
        assert_eq!(overlay.unsaved, std::slice::from_ref(&path), "{text:?}");

        files.saved.set_saved(&path, " ".repeat(32));
        let at_limit = read(&files, Disk);
        assert_eq!(&*text_in(&at_limit.db, file), " ".repeat(32));
    }
}

/// The last edit empties a buffer; nothing saved equals it, so it still
/// takes precedence over an older buffer.
#[test]
fn an_emptied_buffer_of_an_oversized_file_keeps_its_precedence() {
    let mut files = MemoryFiles::over(Vfs::new().with_max_file_size(32));
    let file = files.add("A.java", SAVED);
    files.edit(1, file, BUFFER);
    files.edit(2, file, "");
    files.saved.set_saved(files.path("A.java"), " ".repeat(33));
    let selected = read(&files, Overlay);
    assert_eq!(&*text_in(&selected.db, file), "");
    assert!(!selected.private, "the workspace shows this text already");
}

/// The open document of a file that no scan has indexed yet belongs to no
/// answer, and a view without an input gets none from a read.
#[test]
fn a_file_or_view_the_database_lacks_is_passed_over() {
    let (mut files, file, path) = opened(BUFFER);
    let pending = Path::new("/virtual/w/Pending.java");
    files.saved.set_saved(pending, "class Pending {}");
    let unindexed = files.vfs.intern_file(pending, FileLanguage::Java);
    assert!(files.vfs.set_overlay(unindexed, "class Pending { }"));
    let view = files.vfs.add_view(file);
    for source in [Overlay, Disk] {
        let selected = read(&files, source);
        assert_eq!(selected.unsaved, std::slice::from_ref(&path), "{source:?}");
        assert_eq!(files.saved.reads_of(pending), 0, "{source:?}");
        assert!(selected.db.lookup_file(unindexed).is_none(), "{source:?}");
        assert!(selected.db.lookup_file(view).is_none(), "{source:?}");
    }
}

#[test]
fn a_severity_floor_reaches_every_folders_configuration() {
    let (mut files, _, _) = opened(BUFFER);
    let mut config = |floor: Option<Severity>| {
        let config = DiagnosticsConfig::new(
            &files.db,
            Default::default(),
            Default::default(),
            Default::default(),
            Default::default(),
            true,
            None,
            None,
        );
        config.set_min_severity(&mut files.db).to(floor);
        config
    };
    let configs = vec![
        ("/w/a".into(), config(None)),
        ("/w/b".into(), config(Some(Severity::Error))),
        ("/w/c".into(), config(Some(Severity::Warning))),
    ];
    files.db.set_diagnostics_configs(configs);
    let floors = |db: &VlieDatabase| -> Vec<_> {
        db.diagnostics_configs()
            .iter()
            .map(|(_, config)| config.min_severity(db))
            .collect()
    };
    let declared = [None, Some(Severity::Error), Some(Severity::Warning)];
    let selected = select_with(
        &files.db,
        &files.vfs,
        &files.overlays,
        Overlay,
        Some(Severity::Error),
        false,
        &files.saved,
    )
    .ok()
    .unwrap();
    assert_eq!(floors(&selected.db), [Some(Severity::Error); 3]);
    assert_eq!(floors(&files.db), declared, "the editor's own floor");
    assert_eq!(floors(&read(&files, Disk).db), declared, "no floor asked");
}
