// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use vlie_project_model::path_map::{PathMap, SessionPaths};

#[test]
fn maps_longest_component_prefix_and_refuses_unmapped_paths() {
    let daemon = tempfile::tempdir().unwrap();
    let library = tempfile::tempdir().unwrap();
    let client = if cfg!(windows) {
        Path::new(r"C:\workspace")
    } else {
        Path::new("/workspace")
    };
    let declarations = [
        format!("{}:{}", client.display(), daemon.path().display()),
        format!(
            "{}:{}",
            client.join("cache").display(),
            library.path().display()
        ),
    ];
    let map = PathMap::new(&declarations).unwrap();
    let source = client.join("src/A.java");
    let target = daemon.path().canonicalize().unwrap().join("src/A.java");
    assert_eq!(map.to_daemon(&source).unwrap(), target);
    assert_eq!(map.to_client(&target).unwrap(), source);
    assert_eq!(
        map.to_daemon(&client.join("cache/lib.jar")).unwrap(),
        library.path().canonicalize().unwrap().join("lib.jar")
    );
    assert!(map.to_daemon(&client.with_file_name("workspace2")).is_err());
    assert!(map.to_daemon(&client.join("../elsewhere")).is_err());
}

#[test]
fn normalizes_client_parents_across_nested_and_sibling_mappings() {
    let workspace = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let nested = tempfile::tempdir().unwrap();
    let root = workspace.path().canonicalize().unwrap();
    let cache_root = cache.path().canonicalize().unwrap();
    let nested_root = nested.path().canonicalize().unwrap();
    // A POSIX client is supported even when the daemon uses Windows paths.
    let map = PathMap::new(&[
        format!("/workspace:{}", root.display()),
        format!("/workspace/nested:{}", nested_root.display()),
        format!("/m2:{}", cache_root.display()),
    ])
    .unwrap();
    assert_eq!(
        map.to_daemon(Path::new("/workspace/nested/../src/A.java"))
            .unwrap(),
        root.join("src/A.java")
    );
    assert_eq!(
        map.to_daemon(Path::new("/workspace/../m2/lib.jar"))
            .unwrap(),
        cache_root.join("lib.jar")
    );
    assert_eq!(
        map.to_client(&cache_root.join("lib.jar")).unwrap(),
        Path::new("/m2/lib.jar")
    );
    let session = SessionPaths::attach(
        map,
        PathBuf::from("/workspace/nested"),
        Path::new(".."),
        std::slice::from_ref(&root),
        &[cache_root.clone(), nested_root],
    )
    .unwrap();
    assert_eq!(session.root(), root);
    assert_eq!(
        session.client_target(Path::new("../src/A.java")).unwrap(),
        root.join("src/A.java")
    );
    assert_eq!(
        session
            .model_target(&root, Path::new("../m2/lib.jar"))
            .unwrap(),
        cache_root.join("lib.jar")
    );
    assert_eq!(
        session
            .workspace_model_target(&root, Path::new("src/A.java"))
            .unwrap(),
        root.join("src/A.java")
    );
    assert!(
        session
            .workspace_model_target(&root, Path::new("../m2/lib.jar"))
            .is_err()
    );
    assert!(
        session
            .model_target(&root, Path::new("../unmapped/lib.jar"))
            .is_err()
    );
}

#[cfg(unix)]
#[test]
fn refuses_symlink_escapes_for_existing_and_missing_files() {
    let daemon = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    std::fs::write(elsewhere.path().join("A.java"), "class A {}\n").unwrap();
    std::os::unix::fs::symlink(elsewhere.path(), daemon.path().join("link")).unwrap();
    std::os::unix::fs::symlink(
        elsewhere.path().join("absent"),
        daemon.path().join("dangling"),
    )
    .unwrap();
    let map = PathMap::new(&[format!("/workspace:{}", daemon.path().display())]).unwrap();
    for path in [
        "/workspace/link/A.java",
        "/workspace/link/missing.kt",
        "/workspace/dangling",
    ] {
        assert!(map.to_daemon(Path::new(path)).is_err(), "{path}");
    }
}
