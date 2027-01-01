// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;
use std::path::{Path, PathBuf};
use vlie_core::{JavaVersion, Language};
use vlie_ide_rename::file_moves::PackageName;
use vlie_lsp::{
    file_ops::{destination_package, file_moves, new_file_text_in_workspace},
    uri,
};
use vlie_vfs::{FileLanguage, Vfs};

/// REQ-9865, REQ-9866: batch planning visits the selected physical
/// sources and coalesces nested exact requests with directory moves.
#[test]
fn file_ops_plan_overlaps_and_language_packages_large_batch() {
    let directory = tempfile::tempdir().unwrap();
    let root = Vfs::canonical_path(directory.path());
    let mut state = vlie_lsp_tests::state::closed_state();
    state.workspace.source_roots.push(root.clone());
    let mut files = Vec::new();
    let mut expected = Vec::new();
    for index in 0..64 {
        let old = root.join(format!("p{index}"));
        let new = root.join(format!("q{index}"));
        let name = format!("C{index}.java");
        let path = old.join(&name);
        let id = state.workspace.vfs.intern_file(&path, FileLanguage::Java);
        state.workspace.vfs.add_view(id);
        expected.push((
            id,
            PackageName::parse(&format!("q{index}"), Language::Java, JavaVersion::LATEST),
            None,
        ));
        files.push(json!({"oldUri": uri::from_path(&old), "newUri": uri::from_path(&new)}));
        files.push(
            json!({"oldUri": uri::from_path(&path), "newUri": uri::from_path(&new.join(&name))}),
        );
    }
    let case = root.join("Case.java");
    std::fs::write(&case, "class Case {}").unwrap();
    let id = state.workspace.vfs.intern_file(&case, FileLanguage::Java);
    files.push(
        json!({"oldUri": uri::from_path(&case), "newUri": uri::from_path(&root.join("case.java"))}),
    );
    expected.push((id, None, Some("case".to_owned())));
    for index in 0..2048 {
        state.workspace.vfs.intern_file(
            root.join(format!("unrelated/C{index}.java")),
            FileLanguage::Java,
        );
    }
    let params = serde_json::from_value(json!({"files": files})).unwrap();
    assert_eq!(file_moves(&state, &params).unwrap(), expected);
}

/// REQ-9867: a new file starts with the package its directory implies,
/// and a Java file with a class named after it.
#[test]
fn a_new_file_starts_with_its_package_and_class() {
    let mut state = vlie_lsp_tests::state::closed_state();
    state.workspace.source_roots = vec![
        PathBuf::from("/w/src/main/java"),
        PathBuf::from("/w/src/main/kotlin"),
    ];
    assert_eq!(
        new_file_text_in_workspace(&state, Path::new("/w/src/main/java/com/acme/Foo.java"))
            .as_deref(),
        Some("package com.acme;\n\npublic class Foo {\n}\n")
    );
    assert_eq!(
        new_file_text_in_workspace(&state, Path::new("/w/src/main/java/Top.java")).as_deref(),
        Some("public class Top {\n}\n")
    );
    assert_eq!(
        new_file_text_in_workspace(&state, Path::new("/w/src/main/kotlin/com/acme/Util.kt"))
            .as_deref(),
        Some("package com.acme\n")
    );
    assert_eq!(
        new_file_text_in_workspace(&state, Path::new("/w/src/main/java/1bad/X.java")),
        None
    );
    // A file whose name is no class name gets its package alone, so the
    // new file parses.
    for stem in ["bad-name", "class"] {
        assert_eq!(
            new_file_text_in_workspace(
                &state,
                &PathBuf::from(format!("/w/src/main/java/com/acme/{stem}.java"))
            )
            .as_deref(),
            Some("package com.acme;\n"),
            "{stem}"
        );
    }
}

/// REQ-9867: package lookup resolves symlinked workspace paths through their
/// canonical source root.
#[cfg(unix)]
#[test]
fn package_of_falls_back_to_canonical_path_for_symlinks() {
    let dir = tempfile::tempdir().unwrap();
    let real_root = dir.path().join("real/src/main/java");
    let pkg_dir = real_root.join("com/acme");
    std::fs::create_dir_all(&pkg_dir).unwrap();
    let link = dir.path().join("alias");
    std::os::unix::fs::symlink(dir.path().join("real"), &link).unwrap();

    let canonical_root = Vfs::canonical_path(&real_root);
    let aliased_file = link.join("src/main/java/com/acme/Foo.java");
    let mut state = vlie_lsp_tests::state::closed_state();
    state.workspace.source_roots = vec![canonical_root];
    assert_eq!(
        destination_package(&state, &aliased_file)
            .map(|(name, _)| name.raw().to_owned())
            .as_deref(),
        Some("com.acme")
    );
    assert_eq!(
        new_file_text_in_workspace(&state, &aliased_file).as_deref(),
        Some("package com.acme;\n\npublic class Foo {\n}\n")
    );
}

/// REQ-9867: package lookup canonicalizes candidate source roots too, so a
/// deeper non-canonical source root wins over a shallower canonical
/// workspace catch-all root.
#[cfg(unix)]
#[test]
fn package_of_canonicalizes_non_canonical_source_roots() {
    let dir = tempfile::tempdir().unwrap();
    let real_workspace = dir.path().join("real");
    let real_root = real_workspace.join("src/main/java");
    let pkg_dir = real_root.join("com/acme");
    std::fs::create_dir_all(&pkg_dir).unwrap();
    let link = dir.path().join("alias");
    std::os::unix::fs::symlink(&real_workspace, &link).unwrap();

    let mut state = vlie_lsp_tests::state::closed_state();
    state.workspace.source_roots = vec![
        link.join("src/main/java"),
        Vfs::canonical_path(&real_workspace),
    ];
    let canonical_file = Vfs::canonical_path(&real_root).join("com/acme/Foo.java");
    assert_eq!(
        destination_package(&state, &canonical_file)
            .map(|(name, _)| name.raw().to_owned())
            .as_deref(),
        Some("com.acme")
    );
}

/// REQ-9867: package lookup matches Windows short-name, ordinary, verbatim,
/// and differently cased drive-letter paths against non-canonical roots.
#[cfg(windows)]
#[test]
fn package_of_matches_windows_short_ordinary_verbatim_and_drive_cases() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("Long Workspace Dir");
    let java_root = workspace.join("src").join("main").join("java");
    std::fs::create_dir_all(java_root.join("com").join("acme")).unwrap();

    let verbatim_ws = workspace.canonicalize().unwrap();
    let strip_verbatim = |path: &Path| -> PathBuf {
        let text = path.to_string_lossy();
        PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text))
    };
    let ordinary_root = strip_verbatim(&java_root.canonicalize().unwrap());
    let flipped_drive = |path: &Path| -> PathBuf {
        let text = path.to_string_lossy();
        let mut chars = text.chars();
        let first = chars.next().unwrap();
        let toggled = if first.is_ascii_uppercase() {
            first.to_ascii_lowercase()
        } else {
            first.to_ascii_uppercase()
        };
        PathBuf::from(format!("{toggled}{}", chars.as_str()))
    };

    let mut state = vlie_lsp_tests::state::closed_state();
    state.workspace.source_roots = vec![ordinary_root.clone(), verbatim_ws];
    let verbatim_file = java_root
        .canonicalize()
        .unwrap()
        .join("com")
        .join("acme")
        .join("New.java");
    let flipped_file = flipped_drive(&ordinary_root)
        .join("com")
        .join("acme")
        .join("New.java");
    assert_eq!(
        destination_package(&state, &verbatim_file)
            .map(|(name, _)| name.raw().to_owned())
            .as_deref(),
        Some("com.acme")
    );
    assert_eq!(
        destination_package(&state, &flipped_file)
            .map(|(name, _)| name.raw().to_owned())
            .as_deref(),
        Some("com.acme")
    );
}
