// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The copies of library documents a client without `vlie-lib` support
//! opens (REQ-9874), and the texts the others were served (REQ-9875).

use std::fs;
use std::path::{Path, PathBuf};

use vlie_core::Language;
use vlie_ide_declaration_rendering::library::LibraryDocument;
use vlie_lsp_editor_state::library_documents::{Served, library_uris, text_hash};
use vlie_lsp_protocol::uri;

/// How many served documents one editor's table holds.
const MAX_SERVED: usize = 256;

fn document(text: &str) -> LibraryDocument {
    LibraryDocument {
        archive: "0a1b".into(),
        binary_name: "java/lang/String".into(),
        language: Language::Java,
        text: text.into(),
        from_source: true,
    }
}

/// The path of the copy of `document` under `root`, written when needed.
fn copy(root: &Path, document: &LibraryDocument) -> Option<PathBuf> {
    library_uris(false, root.to_path_buf())
        .uri(document)
        .and_then(|uri| uri::to_path(&uri))
}

fn set_readonly(path: &Path, readonly: bool) {
    let mut permissions = fs::metadata(path).unwrap().permissions();
    permissions.set_readonly(readonly);
    fs::set_permissions(path, permissions).unwrap();
}

/// The names beside the copy at `path`, which a finished write leaves alone.
fn names_beside(path: &Path) -> Vec<String> {
    fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect()
}

#[test]
fn a_client_without_content_gets_an_extracted_copy() {
    let root = tempfile::tempdir().unwrap();
    let uris = library_uris(false, root.path().to_path_buf());
    let first = uris.uri(&document("class String {}")).unwrap();
    let path = uri::to_path(&first).unwrap();
    assert_eq!(path, root.path().join("0a1b/java/lang/String.java"));
    assert_eq!(fs::read_to_string(&path).unwrap(), "class String {}");
    assert!(fs::metadata(&path).unwrap().permissions().readonly());
    let again = uris.uri(&document("final class String {}")).unwrap();
    assert_eq!(again, first);
    assert_eq!(fs::read_to_string(&path).unwrap(), "final class String {}");
    assert_eq!(names_beside(&path), ["String.java"]);
}

#[test]
fn a_client_with_content_gets_a_library_uri() {
    let root = tempfile::tempdir().unwrap();
    let uris = library_uris(true, root.path().to_path_buf());
    let uri = uris.uri(&document("")).unwrap();
    assert_eq!(uri.0, "vlie-lib:///0a1b/java/lang/String.java");
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0, "no copy");
}

#[test]
fn a_kotlin_document_keeps_its_extension() {
    let root = tempfile::tempdir().unwrap();
    let mut kotlin = document("class Result");
    kotlin.binary_name = "kotlin/Result".into();
    kotlin.language = Language::Kotlin;
    assert_eq!(
        copy(root.path(), &kotlin),
        Some(root.path().join("0a1b/kotlin/Result.kt"))
    );
}

/// An editor that reads the file while nothing changed keeps its text, so a
/// copy that matches isn't written again. The text is longer than the blocks
/// it is compared in.
#[cfg(unix)]
#[test]
fn a_matching_copy_is_left_alone() {
    use std::os::unix::fs::MetadataExt as _;
    let root = tempfile::tempdir().unwrap();
    for length in [0, 8191, 8192, 8193, 20_000] {
        let text = "x".repeat(length);
        let path = copy(root.path(), &document(&text)).unwrap();
        // The open file holds its inode, so a replacement can't reuse it.
        let held = fs::File::open(&path).unwrap();
        assert_eq!(copy(root.path(), &document(&text)), Some(path.clone()));
        assert_eq!(
            fs::metadata(&path).unwrap().ino(),
            held.metadata().unwrap().ino(),
            "{length} bytes"
        );
    }
}

/// A copy that someone changed, even to a text of the same length, holds the
/// library's text again after the next request.
#[test]
fn a_copy_that_was_changed_is_written_again() {
    let text = "x".repeat(8200);
    let early = format!("y{}", &text[1..]);
    let late = format!("{}y", &text[1..]);
    for (case, left, readonly) in [
        ("first block", early.as_str(), true),
        ("last block", &late, true),
        ("shorter", &text[1..], true),
        ("longer", &format!("{text}x"), true),
        ("empty", "", true),
        ("writable", &text, false),
    ] {
        let root = tempfile::tempdir().unwrap();
        let path = copy(root.path(), &document(&text)).unwrap();
        set_readonly(&path, false);
        fs::write(&path, left).unwrap();
        set_readonly(&path, readonly);
        assert_eq!(copy(root.path(), &document(&text)), Some(path.clone()));
        assert!(fs::read_to_string(&path).unwrap() == text, "{case}");
        let permissions = fs::metadata(&path).unwrap().permissions();
        assert!(permissions.readonly(), "{case}");
    }
}

#[test]
fn two_writes_of_one_copy_both_succeed() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("0a1b/java/lang/String.java");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    // What a writer that was killed leaves behind stops no later one.
    let held = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&held, "class String {}").unwrap();
    set_readonly(&held, true);
    assert_eq!(
        copy(root.path(), &document("class String {}")),
        Some(path.clone())
    );
    let text = |n: usize| format!("class String {{ int n = {n}; }}");
    let writers: Vec<_> = (0..8)
        .map(|n| {
            let root = root.path().to_path_buf();
            let document = document(&text(n));
            std::thread::spawn(move || copy(&root, &document))
        })
        .collect();
    for writer in writers {
        assert_eq!(writer.join().unwrap(), Some(path.clone()));
    }
    let left = fs::read_to_string(&path).unwrap();
    assert!((0..8).any(|n| left == text(n)), "one whole text: {left}");
}

#[test]
fn a_name_that_leaves_the_library_root_gets_no_copy() {
    for (archive, name) in [
        ("0a1b", "../../evil"),
        ("0a1b", "java/../../../evil"),
        ("0a1b", "/evil"),
        ("0a1b", ""),
        ("..", "evil"),
        ("", "evil"),
        ("not-hex", "evil"),
    ] {
        let parent = tempfile::tempdir().unwrap();
        let root = parent.path().join("library");
        let mut climbing = document("class Evil {}");
        climbing.archive = archive.into();
        climbing.binary_name = name.into();
        assert_eq!(copy(&root, &climbing), None, "{archive}/{name}");
        assert!(!root.exists(), "{archive}/{name}");
        assert!(!parent.path().join("evil.java").exists());
    }
}

#[cfg(unix)]
#[test]
fn a_symlinked_cache_directory_cannot_escape_the_library_root() {
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("library");
    let outside = parent.path().join("outside");
    fs::create_dir_all(root.join("0a1b")).unwrap();
    fs::create_dir(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, root.join("0a1b/java")).unwrap();
    assert_eq!(copy(&root, &document("class String {}")), None);
    assert!(!outside.join("lang").exists());
}

/// The cache itself may be a link, and the client opens the path it was
/// given, not where the link leads.
#[cfg(unix)]
#[test]
fn a_linked_library_root_is_used_under_its_own_name() {
    let parent = tempfile::tempdir().unwrap();
    let (real, root) = (parent.path().join("real"), parent.path().join("library"));
    fs::create_dir(&real).unwrap();
    std::os::unix::fs::symlink(&real, &root).unwrap();
    assert_eq!(
        copy(&root, &document("class String {}")),
        Some(root.join("0a1b/java/lang/String.java"))
    );
    assert!(real.join("0a1b/java/lang/String.java").is_file());
}

/// Something other than a file in the copy's place is left as it is.
#[test]
fn a_place_that_holds_no_file_gets_no_copy() {
    let root = tempfile::tempdir().unwrap();
    let place = root.path().join("0a1b/java/lang/String.java");
    fs::create_dir_all(&place).unwrap();
    assert_eq!(copy(root.path(), &document("class String {}")), None);
    assert!(place.is_dir());
    assert_eq!(names_beside(&place), ["String.java"]);

    #[cfg(unix)]
    {
        let target = root.path().join("target");
        fs::write(&target, "mine").unwrap();
        fs::remove_dir(&place).unwrap();
        std::os::unix::fs::symlink(&target, &place).unwrap();
        assert_eq!(copy(root.path(), &document("class String {}")), None);
        assert_eq!(fs::read_to_string(&target).unwrap(), "mine");
    }
}

#[test]
fn a_cache_that_cannot_be_created_gives_no_copy() {
    let parent = tempfile::tempdir().unwrap();
    let file = parent.path().join("file");
    fs::write(&file, "").unwrap();
    assert_eq!(copy(&file, &document("")), None, "the root is a file");
    assert_eq!(copy(&file.join("library"), &document("")), None);
    let root = parent.path().join("library");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("0a1b"), "").unwrap();
    assert_eq!(copy(&root, &document("")), None, "the archive is a file");
}

fn name(index: usize) -> String {
    format!("doc/{index}.java")
}

/// A table of the documents `0..count`, each served with its index as hash.
fn served(count: usize) -> Served {
    let mut served = Served::default();
    for index in 0..count {
        served.serve(name(index), index as u64);
    }
    served
}

#[test]
fn a_full_table_gives_up_the_document_served_longest_ago() {
    for (count, held, oldest) in [
        (MAX_SERVED - 1, MAX_SERVED - 1, 0),
        (MAX_SERVED, MAX_SERVED, 0),
        (MAX_SERVED + 1, MAX_SERVED, 1),
        (MAX_SERVED + 2, MAX_SERVED, 2),
    ] {
        let served = served(count);
        assert_eq!(served.len(), held, "{count} served");
        assert!(served.contains_key(&name(oldest)), "{count} served");
        assert!(served.contains_key(&name(count - 1)), "{count} served");
        assert!(
            oldest == 0 || !served.contains_key(&name(oldest - 1)),
            "{count} served"
        );
    }
}

#[test]
fn a_document_served_again_takes_the_new_hash_and_lives_longer() {
    let mut served = served(MAX_SERVED);
    served.serve(name(0), 999);
    assert_eq!(served.len(), MAX_SERVED, "no document is given up");
    served.serve(name(MAX_SERVED), 0);
    assert!(served.contains_key(&name(0)));
    assert!(!served.contains_key(&name(1)), "now the oldest");
    let hash = |path: String| {
        served
            .snapshot()
            .into_iter()
            .find_map(|(served, hash)| (served == path).then_some(hash))
    };
    assert_eq!(hash(name(0)), Some(999));
}

/// A closed document leaves its place free, and its former place in the
/// order costs no other document one.
#[test]
fn a_closed_document_makes_room_for_one_more() {
    let mut served = served(MAX_SERVED);
    served.forget(&name(5));
    served.forget("doc/never-served.java");
    assert_eq!(served.len(), MAX_SERVED - 1);
    assert!(!served.contains_key(&name(5)));
    served.serve(name(5), 5);
    assert_eq!(served.len(), MAX_SERVED);
    assert!(served.contains_key(&name(0)), "nothing was given up");
    for index in 0..5 {
        served.serve(name(1000 + index), 0);
    }
    assert!(served.contains_key(&name(5)), "served last but five");
    assert!(!served.contains_key(&name(4)));
}

#[test]
fn a_snapshot_lists_documents_from_the_least_recently_served() {
    let mut served = served(3);
    served.serve(name(0), 7);
    assert_eq!(
        served.snapshot(),
        [(name(1), 1), (name(2), 2), (name(0), 7)]
    );
    for index in 0..3 {
        assert!(!served.is_empty());
        served.forget(&name(index));
    }
    assert!(served.is_empty());
    assert_eq!(served.snapshot(), []);
}

/// The hash stands for the text when a model change may have changed it.
#[test]
fn a_text_hash_follows_the_text() {
    let hash = text_hash("class A {}");
    assert_eq!(text_hash(&String::from("class A {}")), hash);
    for other in ["", "class A { }", "class B {}"] {
        assert_ne!(text_hash(other), hash, "{other:?}");
    }
}
