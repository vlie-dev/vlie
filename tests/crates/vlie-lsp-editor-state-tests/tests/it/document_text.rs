// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! One physical file's text across its compilation views.

use std::path::Path;
use std::sync::Arc;

use salsa::{Durability, Setter as _};
use vlie_core::{FileId, Language, Undecodable, UndecodableSequence};
use vlie_lsp_editor_state::document_text::{
    file_language, language_of, missing_from_db_or_workspace, same_text, text_changes,
};
use vlie_salsa::{Db as _, VfsChange, VlieDatabase, Workspace, apply_vfs_changes};
use vlie_vfs::FileLanguage;

use crate::support::{Files, text_in};

/// The changes that give every view of `file` the text, as the server asks
/// for them, applied. Returns how many there were.
fn give(
    files: &mut Files,
    file: FileId,
    text: &str,
    undecodable: Option<&Arc<Undecodable>>,
    durability: Durability,
) -> usize {
    let changes = text_changes(
        &files.db,
        &files.vfs,
        file,
        &Arc::from(text),
        undecodable,
        durability,
    );
    apply_vfs_changes(&mut files.db, &changes);
    changes.len()
}

#[test]
fn every_view_of_a_file_takes_the_new_text() {
    let mut files = Files::new();
    let file = files.add("A.java", "class A {}");
    let view = files.add_view(file);
    let other = files.add("B.java", "class B {}");
    for (named, text) in [(file, "class A { }"), (view, "class A {  }")] {
        assert_eq!(give(&mut files, named, text, None, Durability::MEDIUM), 2);
        assert_eq!(&*files.text(file), text, "through {named:?}");
        assert_eq!(&*files.text(view), text, "through {named:?}");
    }
    assert_eq!(&*files.text(other), "class B {}");
}

/// A write cancels running analysis, so a view that holds the text already
/// gets none.
#[test]
fn only_views_that_differ_are_written() {
    let mut files = Files::new();
    let file = files.add("A.java", "old");
    let view = files.add_view(file);
    apply_vfs_changes(
        &mut files.db,
        &[VfsChange::modify(
            view,
            Arc::from("new"),
            Durability::MEDIUM,
        )],
    );
    assert_eq!(give(&mut files, file, "new", None, Durability::MEDIUM), 1);
    assert_eq!(give(&mut files, file, "new", None, Durability::MEDIUM), 0);
}

/// REQ-1033: the saved text an edit left at low durability is written again
/// at a saved file's durability, and never the other way round.
#[test]
fn an_equal_text_is_written_only_to_raise_its_durability() {
    let mut files = Files::new();
    let file = files.add("A.java", "old");
    assert_eq!(give(&mut files, file, "text", None, Durability::LOW), 1);
    assert_eq!(give(&mut files, file, "text", None, Durability::LOW), 0);
    assert_eq!(give(&mut files, file, "text", None, Durability::MEDIUM), 1);
    assert_eq!(give(&mut files, file, "text", None, Durability::LOW), 0);
}

/// REQ-8271: the bytes a file's encoding couldn't map belong to the text on
/// disk, so an editor's equal text drops them and a close brings them back.
#[test]
fn an_undecodable_record_is_written_with_an_equal_text() {
    let mut files = Files::new();
    let text = "// \u{fffd}";
    let file = files.add("A.java", text);
    let record = Arc::new(Undecodable {
        encoding: "UTF-8".into(),
        sequences: Box::new([UndecodableSequence {
            offset: 3,
            bytes: Box::new([0xff]),
        }]),
    });
    let medium = Durability::MEDIUM;
    assert_eq!(give(&mut files, file, text, Some(&record), medium), 1);
    let held = files.source(file).raw_undecodable(&files.db);
    assert_eq!(held, Some(record.clone()));
    assert_eq!(give(&mut files, file, text, Some(&record), medium), 0);
    assert_eq!(give(&mut files, file, text, None, Durability::LOW), 1);
    assert_eq!(files.source(file).raw_undecodable(&files.db), None);
}

#[test]
fn a_view_without_an_input_is_left_out() {
    let mut files = Files::new();
    let file = files.add("A.java", "old");
    let unindexed = files.vfs.add_view(file);
    assert_eq!(give(&mut files, file, "new", None, Durability::MEDIUM), 1);
    assert_eq!(&*files.text(file), "new");
    assert!(files.db.lookup_file(unindexed).is_none());
}

#[test]
fn a_file_is_missing_without_an_input_or_a_place_in_the_workspace() {
    let mut files = Files::new();
    let listed = files.add("A.java", "");
    let unlisted = files.add("B.java", "");
    let workspace = files.db.workspace().unwrap();
    workspace.set_files(&mut files.db).to(Arc::from([listed]));
    let unindexed = files.vfs.add_view(listed);
    for (ids, missing) in [
        (&[][..], false),
        (&[listed], false),
        (&[unlisted], true),
        (&[unindexed], true),
        (&[listed, unlisted], true),
        (&[unindexed, listed], true),
    ] {
        assert_eq!(
            missing_from_db_or_workspace(&files.db, ids),
            missing,
            "{ids:?}"
        );
    }
}

/// Before the first scan no workspace lists files, so an input is enough.
#[test]
fn a_database_without_a_workspace_misses_only_inputs() {
    let mut db = VlieDatabase::new();
    let file = FileId::new(0);
    assert!(missing_from_db_or_workspace(&db, &[file]));
    apply_vfs_changes(
        &mut db,
        &[VfsChange::create(
            file,
            Arc::from("text"),
            Language::Java,
            "A.java".into(),
            Durability::LOW,
        )],
    );
    assert_eq!(&*text_in(&db, file), "text");
    assert!(!missing_from_db_or_workspace(&db, &[file]));
    let workspace = Workspace::new(&db, Arc::from([]));
    db.set_workspace(workspace);
    assert!(missing_from_db_or_workspace(&db, &[file]));
}

#[test]
fn a_shared_or_an_equal_text_is_the_same() {
    let text: Arc<str> = Arc::from("a");
    assert!(same_text(&text, &text.clone()));
    assert!(same_text(&text, &Arc::from("a")), "another allocation");
    assert!(!same_text(&text, &Arc::from("b")));
    assert!(!same_text(&text, &Arc::from("a ")));
}

/// The extension decides, as `javac` and `kotlinc` read it: in lower case.
#[test]
fn a_path_names_its_language_by_extension() {
    for (path, language, file) in [
        ("/w/A.java", Language::Java, FileLanguage::Java),
        ("/w/A.kt", Language::Kotlin, FileLanguage::Kotlin),
        (
            "/w/build.gradle.kts",
            Language::KotlinScript,
            FileLanguage::KotlinScript,
        ),
        ("/w/A.java.txt", Language::Unknown, FileLanguage::Unknown),
        ("/w/A.JAVA", Language::Unknown, FileLanguage::Unknown),
        ("/w/java", Language::Unknown, FileLanguage::Unknown),
        ("/w/.java", Language::Unknown, FileLanguage::Unknown),
        ("/w.java/A", Language::Unknown, FileLanguage::Unknown),
    ] {
        let found = language_of(Path::new(path));
        assert_eq!(found, language, "{path}");
        assert_eq!(file_language(found), file, "{path}");
    }
}
