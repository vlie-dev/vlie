// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;
use vlie_ide_declaration_rendering::library::LibraryDocument;
use vlie_lsp_protocol::{library_uris::LibraryUris, uri};

fn document(text: &str) -> LibraryDocument {
    LibraryDocument {
        archive: "0a1b".into(),
        binary_name: "java/lang/String".into(),
        language: vlie_core::Language::Java,
        text: text.into(),
        from_source: true,
    }
}

#[test]
fn a_client_without_content_gets_an_extracted_copy() {
    let root = tempfile::tempdir().unwrap();
    let uris = LibraryUris::new(false, root.path().to_path_buf());
    let first = uris.uri(&document("class String {}")).unwrap();
    let path = uri::to_path(&first).unwrap();
    assert_eq!(path, root.path().join("0a1b/java/lang/String.java"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "class String {}");
    assert!(std::fs::metadata(&path).unwrap().permissions().readonly());
    let again = uris.uri(&document("final class String {}")).unwrap();
    assert_eq!(again, first);
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "final class String {}"
    );
}

#[test]
fn two_writes_of_one_copy_both_succeed() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("0a1b/java/lang/String.java");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let held = path.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&held, "class String {}").unwrap();
    let mut permissions = std::fs::metadata(&held).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&held, permissions).unwrap();
    assert_eq!(
        LibraryUris::new(false, root.path().to_path_buf())
            .uri(&document("class String {}"))
            .and_then(|uri| uri::to_path(&uri)),
        Some(path.clone())
    );
    let writers: Vec<_> = (0..8)
        .map(|n| {
            let root = root.path().to_path_buf();
            std::thread::spawn(move || {
                LibraryUris::new(false, root)
                    .uri(&document(&format!("class String {{ int n = {n}; }}")))
                    .and_then(|uri| uri::to_path(&uri))
            })
        })
        .collect();
    for writer in writers {
        assert_eq!(writer.join().unwrap(), Some(path.clone()));
    }
}

#[test]
fn a_climbing_binary_name_gets_no_copy() {
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("library");
    let mut climbing = document("class Evil {}");
    climbing.binary_name = "../../evil".into();
    assert_eq!(LibraryUris::new(false, root.clone()).uri(&climbing), None);
    assert!(!parent.path().join("evil.java").exists());
    assert!(!root.exists());
}

#[test]
fn a_client_with_content_gets_a_library_uri() {
    let uris = LibraryUris::new(true, PathBuf::new());
    let uri = uris.uri(&document("")).unwrap();
    assert_eq!(uri.0, "vlie-lib:///0a1b/java/lang/String.java");
}

#[cfg(unix)]
#[test]
fn a_symlinked_cache_directory_cannot_escape_the_library_root() {
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("library");
    let outside = parent.path().join("outside");
    std::fs::create_dir_all(root.join("0a1b")).unwrap();
    std::fs::create_dir(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, root.join("0a1b/java")).unwrap();
    assert_eq!(
        LibraryUris::new(false, root.clone()).uri(&document("class String {}")),
        None
    );
    assert!(!outside.join("lang").exists());
}
