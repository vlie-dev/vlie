// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which paths are sources, build inputs and published models.

use std::path::{Path, PathBuf};

use vlie_lsp_watch::{canonical_target_path, is_conventional_input, is_published_model, is_source};
use vlie_sync_dispatch::BuildInputs;

use crate::support::project;

/// REQ-1132: the files a sync conventionally reads and the model it
/// writes are told apart from sources.
#[test]
fn conventional_inputs_are_told_apart_from_sources() {
    for input in [
        "/w/pom.xml",
        "/w/app/build.gradle",
        "/w/gradle/conventions.gradle",
        "/w/gradle/libs.versions.toml",
        "/w/gradle.properties",
        "/w/.mvn/maven.config",
        "/w/buildSrc/src/main/java/Plugin.java",
        "/w/.vlie/project.json",
    ] {
        assert!(is_conventional_input(Path::new(input)), "{input}");
    }
    for pattern in BuildInputs::name_patterns() {
        let input = format!("/w/app/{}", pattern.replace('*', "x"));
        assert!(is_conventional_input(Path::new(&input)), "{input}");
    }
    for other in ["/w/src/App.java", "/w/src/App.kts", "/w/project.json"] {
        assert!(!is_conventional_input(Path::new(other)), "{other}");
    }
}

/// Only the extension decides, as it is written, because that is what the
/// client's pattern `**/*.{java,kt,kts}` names.
#[test]
fn sources_are_told_by_their_extension() {
    for (path, source) in [
        ("/w/A.java", true),
        ("/w/a.b.kt", true),
        ("/w/build.gradle.kts", true),
        ("/w/A.JAVA", false),
        ("/w/A.java.orig", false),
        ("/w/A.javax", false),
        ("/w/java", false),
        ("/w/.kt", false),
        ("/w/A.groovy", false),
    ] {
        assert_eq!(is_source(Path::new(path)), source, "{path}");
    }
}

#[test]
fn the_published_model_is_the_one_in_the_store_directory() {
    for (path, model) in [
        ("/w/.vlie/project.json", true),
        ("/w/app/.vlie/project.json", true),
        (".vlie/project.json", true),
        ("/w/project.json", false),
        ("/w/x.vlie/project.json", false),
        ("/w/.vlie/old-project.json", false),
        ("/w/.vlie/project.json/part", false),
    ] {
        assert_eq!(is_published_model(Path::new(path)), model, "{path}");
    }
}

/// Everything below a `buildSrc` is an input (REQ-1132), and a name that only
/// contains the word is none.
#[test]
fn a_build_source_directory_makes_its_files_inputs() {
    for (path, input) in [
        ("/w/buildSrc", true),
        ("/w/buildSrc/build/Generated.class", true),
        ("/w/buildSrcs/A.groovy", false),
        ("/w/src/buildSrc.txt", false),
        ("/w/gradle/libs.toml", false),
        ("/w/libs.versions.toml", false),
    ] {
        assert_eq!(is_conventional_input(Path::new(path)), input, "{path}");
    }
}

/// A configuration that is missing, and one whose directory is missing too,
/// keep their names below the deepest directory that exists.
#[test]
fn a_target_keeps_the_names_that_do_not_exist() {
    let project = project();
    let root = &project.root;
    let file = project.write("app/present.jsonl", "");
    for (given, expected) in [
        (root.join("present.jsonl"), file),
        (root.join("missing.jsonl"), root.join("missing.jsonl")),
        (root.join("a/b/c.jsonl"), root.join("a/b/c.jsonl")),
        (root.join("a/../b/./c.jsonl"), root.join("b/c.jsonl")),
        (root.join("../top.jsonl"), project.base.join("top.jsonl")),
        (root.clone(), root.clone()),
        (PathBuf::from("/"), PathBuf::from("/")),
        // A file on the way is a name as any other.
        (
            root.join("present.jsonl/x.jsonl"),
            root.join("present.jsonl/x.jsonl"),
        ),
    ] {
        assert_eq!(canonical_target_path(&given), expected, "{given:?}");
    }
}

/// The directory of a target resolves, and a target that is a link stays the
/// name that is watched, or its replacement would go unseen.
#[cfg(unix)]
#[test]
fn a_target_resolves_its_directory_and_not_its_own_name() {
    let project = project();
    let real = project.write("real/baseline.jsonl", "");
    let real_dir = real.parent().unwrap().to_path_buf();
    let alias = project.base.join("alias");
    std::os::unix::fs::symlink(&real_dir, &alias).unwrap();
    std::os::unix::fs::symlink(&real, project.root.join("link.jsonl")).unwrap();
    assert_eq!(
        canonical_target_path(&alias.join("new/late.jsonl")),
        real_dir.join("new/late.jsonl")
    );
    assert_eq!(
        canonical_target_path(&project.root.join("link.jsonl")),
        project.root.join("link.jsonl")
    );
}

/// `..` after a symlinked directory follows the symlink target first, matching
/// POSIX resolution instead of folding `symlink/..` lexically before canonicalizing.
#[cfg(unix)]
#[test]
fn a_target_resolves_symlink_before_parent_dir_traversal() {
    let project = project();
    let nested = project.base.join("sub/real");
    std::fs::create_dir_all(&nested).unwrap();
    let link = project.base.join("link");
    std::os::unix::fs::symlink(&nested, &link).unwrap();

    // `link/..` must land in `sub`, not `base`.
    assert_eq!(
        canonical_target_path(&link.join("../sibling.jsonl")),
        project.base.join("sub/sibling.jsonl")
    );
    // Missing segment followed by `..` after a symlink still resolves the symlink first.
    assert_eq!(
        canonical_target_path(&link.join("missing/../target.jsonl")),
        nested.join("target.jsonl")
    );
}

/// Relative paths resolve existing `.`/`..` directory prefixes while keeping
/// non-existent relative paths normalized and relative.
#[test]
fn canonical_target_path_handles_relative_dot_and_parent_segments() {
    let cwd = vlie_vfs::Vfs::canonical_path(Path::new("."));
    let parent = vlie_vfs::Vfs::canonical_path(Path::new(".."));

    assert_eq!(canonical_target_path(Path::new("")), PathBuf::from(""));
    assert_eq!(canonical_target_path(Path::new(".")), cwd);
    assert_eq!(canonical_target_path(Path::new("..")), parent);
    assert_eq!(
        canonical_target_path(Path::new("../nonexistent_target.jsonl")),
        parent.join("nonexistent_target.jsonl")
    );
    assert_eq!(
        canonical_target_path(Path::new("./nonexistent_dir/a/../b.jsonl")),
        PathBuf::from("nonexistent_dir/b.jsonl")
    );
    assert_eq!(
        canonical_target_path(Path::new("nonexistent_dir/sub/../leaf.jsonl")),
        PathBuf::from("nonexistent_dir/leaf.jsonl")
    );
    assert_eq!(
        canonical_target_path(Path::new("nonexistent_leaf.jsonl")),
        PathBuf::from("nonexistent_leaf.jsonl")
    );
    // Repeated slashes and trailing `.` normalize consistently with absolute paths.
    assert_eq!(
        canonical_target_path(Path::new("/nonexistent_abs/a/./b/../c.jsonl")),
        PathBuf::from("/nonexistent_abs/a/c.jsonl")
    );
    assert_eq!(
        canonical_target_path(Path::new("/../../nonexistent_root.jsonl")),
        PathBuf::from("/nonexistent_root.jsonl")
    );
}

/// `Vfs::canonical_target_path` preserves every directory symlink boundary even
/// when nested symlinks chain through multiple `..` hops and missing leaves.
#[cfg(unix)]
#[test]
fn canonical_target_path_chains_multiple_directory_symlinks_and_preserves_file_links() {
    let project = project();
    let deep = project.base.join("outer/middle/inner");
    let peer = project.base.join("outer/peer");
    std::fs::create_dir_all(&deep).unwrap();
    std::fs::create_dir_all(&peer).unwrap();

    let link_inner = project.base.join("shortcut");
    std::os::unix::fs::symlink(&deep, &link_inner).unwrap();
    let link_peer = project.base.join("outer/middle/to_peer");
    std::os::unix::fs::symlink(&peer, &link_peer).unwrap();

    // `shortcut/../to_peer/missing/file.toml` follows `shortcut` -> `inner`,
    // climbs to `middle`, follows `to_peer` -> `peer`, and preserves the
    // missing tail segments.
    assert_eq!(
        canonical_target_path(&link_inner.join("../to_peer/missing/file.toml")),
        peer.join("missing/file.toml")
    );

    // A dangling file symlink stays at its canonical parent + symlink name.
    let dangling = peer.join("dangling.toml");
    std::os::unix::fs::symlink(peer.join("absent_target.toml"), &dangling).unwrap();
    assert_eq!(
        canonical_target_path(&link_inner.join("../to_peer/dangling.toml")),
        dangling
    );
}
