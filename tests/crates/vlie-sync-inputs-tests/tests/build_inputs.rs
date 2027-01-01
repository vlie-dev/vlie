// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public build input discovery, content snapshot, and model freshness
//! tests.

use std::path::{Path, PathBuf};
use vlie_sync_inputs::build_inputs::{build_file_for, folder_holding};
use vlie_test_support as _;

/// A descriptor uses root order, then descriptor preference, and a
/// document selects its deepest folder even when that folder has no
/// descriptor.
#[test]
fn build_file_for_respects_folder_and_descriptor_precedence() {
    let temp = tempfile::tempdir().unwrap();
    let outer = temp.path().join("outer");
    let inner = outer.join("inner");
    std::fs::create_dir_all(&inner).unwrap();
    std::fs::write(outer.join("pom.xml"), "").unwrap();
    std::fs::write(outer.join("build.gradle.kts"), "").unwrap();
    let roots = [outer.clone(), inner.clone()];
    assert_eq!(
        build_file_for(&roots, None),
        Some(outer.join("build.gradle.kts"))
    );
    let document = inner.join("src/Missing.kt");
    assert_eq!(build_file_for(&roots, Some(&document)), None);
    std::fs::write(inner.join("BUILD"), "").unwrap();
    assert_eq!(
        build_file_for(&roots, Some(&document)),
        Some(inner.join("BUILD"))
    );
    let through_missing = outer.join("missing/../inner/src/Missing.kt");
    assert_eq!(
        build_file_for(&roots, Some(&through_missing)),
        Some(inner.join("BUILD"))
    );
}

/// The physical document path can select a folder named through a link.
#[cfg(unix)]
#[test]
fn build_file_for_preserves_the_linked_folder_spelling() {
    let temp = tempfile::tempdir().unwrap();
    let physical = temp.path().join("physical");
    let logical = temp.path().join("logical");
    std::fs::create_dir(&physical).unwrap();
    std::os::unix::fs::symlink(&physical, &logical).unwrap();
    std::fs::write(physical.join("pom.xml"), "").unwrap();
    let document = physical.join("src/Missing.java");
    assert_eq!(
        folder_holding(std::slice::from_ref(&logical), &document),
        Some(logical.clone())
    );
    assert_eq!(
        build_file_for(std::slice::from_ref(&logical), Some(&document)),
        Some(logical.join("pom.xml"))
    );
}

#[test]
fn a_path_belongs_to_its_deepest_folder() {
    let roots = [PathBuf::from("/w"), PathBuf::from("/w/app")];
    assert_eq!(
        folder_holding(&roots, Path::new("/w/app/build.gradle")),
        Some(PathBuf::from("/w/app"))
    );
    assert_eq!(
        folder_holding(&roots, Path::new("/w/pom.xml")),
        Some(PathBuf::from("/w"))
    );
    assert_eq!(folder_holding(&roots, Path::new("/x/pom.xml")), None);
}

/// Missing intermediate directories do not change the physical
/// ownership of a path that goes back up through them.
#[test]
fn folder_holding_resolves_parent_after_missing_directory() {
    let temp = tempfile::tempdir().unwrap();
    let outer = temp.path().to_path_buf();
    let inner = outer.join("inner");
    std::fs::create_dir(&inner).unwrap();
    let roots = [outer.clone(), inner.clone()];
    let path = outer.join("missing/../inner/App.java");
    assert_eq!(folder_holding(&roots, &path), Some(inner));
}

#[cfg(unix)]
#[test]
fn folder_holding_matches_files_reached_through_a_workspace_alias() {
    use std::os::unix::fs::symlink;

    let real = tempfile::tempdir().unwrap();
    let inner = real.path().join("inner");
    let file = inner.join("src/App.java");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "class App {}").unwrap();
    let missing = inner.join("src/test/java/Missing.java");

    let alias_parent = tempfile::tempdir().unwrap();
    let outer_alias = alias_parent.path().join("outer-alias");
    let inner_alias = alias_parent.path().join("inner-alias");
    symlink(real.path(), &outer_alias).unwrap();
    symlink(&inner, &inner_alias).unwrap();

    // Single aliased root matches canonical file path and missing descendant.
    let single = vec![outer_alias.clone()];
    assert_eq!(folder_holding(&single, &file), Some(outer_alias.clone()));
    assert_eq!(folder_holding(&single, &missing), Some(outer_alias));

    // Overlapping real outer root + aliased deeper root must choose the deeper root
    // for both existing and missing files under the deeper folder.
    let overlapping = vec![real.path().canonicalize().unwrap(), inner_alias.clone()];
    assert_eq!(
        folder_holding(&overlapping, &file),
        Some(inner_alias.clone()),
        "an aliased deeper folder must win over an outer real folder"
    );
    assert_eq!(
        folder_holding(&overlapping, &missing),
        Some(inner_alias),
        "a missing file under an aliased deeper folder must still select that folder"
    );
    assert_eq!(
        folder_holding(&overlapping, &real.path().join("pom.xml")),
        Some(real.path().canonicalize().unwrap())
    );
}

#[cfg(windows)]
#[test]
fn folder_holding_matches_overlapping_verbatim_and_ordinary_windows_roots() {
    let strip_verbatim = |path: &Path| -> PathBuf {
        let text = path.to_string_lossy();
        PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text))
    };
    let tmp = tempfile::tempdir().unwrap();
    let verbatim_outer = tmp.path().canonicalize().unwrap();
    let ordinary_outer = strip_verbatim(&verbatim_outer);
    let verbatim_inner = verbatim_outer.join("inner");
    let ordinary_inner = ordinary_outer.join("inner");
    let file = ordinary_inner.join("src/App.java");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "class App {}").unwrap();
    let missing = verbatim_inner.join("src/test/java/Missing.java");

    let roots = vec![ordinary_outer.clone(), verbatim_inner.clone()];
    assert_eq!(folder_holding(&roots, &file), Some(verbatim_inner.clone()));
    assert_eq!(folder_holding(&roots, &missing), Some(verbatim_inner));
    assert_eq!(
        folder_holding(&roots, &verbatim_outer.join("pom.xml")),
        Some(ordinary_outer)
    );
}

#[test]
fn build_file_for_requires_exact_workspace_file() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    std::fs::create_dir(root.join("workspace")).unwrap();
    let roots = [root.to_path_buf()];
    assert!(build_file_for(&roots, None).is_none());
    std::fs::remove_dir(root.join("workspace")).unwrap();
    std::fs::write(root.join("workspace"), "").unwrap();
    assert!(build_file_for(&roots, None).is_none());
    std::fs::remove_file(root.join("workspace")).unwrap();
    std::fs::write(root.join("WORKSPACE"), "").unwrap();
    assert_eq!(build_file_for(&roots, None), Some(root.join("WORKSPACE")));
    std::fs::write(root.join("MODULE.bazel"), "").unwrap();
    assert_eq!(
        build_file_for(&roots, None),
        Some(root.join("MODULE.bazel"))
    );
}
