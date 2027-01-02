// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use vlie_project_model::path_map::{PathMap, SessionPaths};

#[test]
fn maps_longest_component_prefix_and_refuses_unmapped_paths() {
    let base = std::path::absolute("virtual-pathmap-prefix").unwrap();
    let daemon = base.join("daemon");
    let library = base.join("library");
    let mut source = vlie_test_mocks::MemoryWorkspaceSource::new(&base);
    source.directory(&daemon);
    source.directory(&library);
    let client = if cfg!(windows) {
        Path::new(r"C:\workspace")
    } else {
        Path::new("/workspace")
    };
    let declarations = [
        format!("{}:{}", client.display(), daemon.display()),
        format!("{}:{}", client.join("cache").display(), library.display()),
    ];
    let map = PathMap::new_from(&source, &declarations).unwrap();
    let client_file = client.join("src/A.java");
    let target = daemon.join("src/A.java");
    assert_eq!(map.to_daemon_from(&source, &client_file).unwrap(), target);
    assert_eq!(map.to_client_from(&source, &target).unwrap(), client_file);
    assert_eq!(
        map.to_daemon_from(&source, &client.join("cache/lib.jar"))
            .unwrap(),
        library.join("lib.jar")
    );
    assert!(
        map.to_daemon_from(&source, &client.with_file_name("workspace2"))
            .is_err()
    );
    assert!(
        map.to_daemon_from(&source, &client.join("../elsewhere"))
            .is_err()
    );
}

#[test]
fn normalizes_client_parents_across_nested_and_sibling_mappings() {
    let base = std::path::absolute("virtual-pathmap-parent").unwrap();
    let root = base.join("workspace");
    let cache_root = base.join("cache");
    let nested_root = base.join("nested");
    let mut source = vlie_test_mocks::MemoryWorkspaceSource::new(&base);
    for path in [&root, &cache_root, &nested_root] {
        source.directory(path);
    }
    // A POSIX client is supported even when the daemon uses Windows paths.
    let map = PathMap::new_from(
        &source,
        &[
            format!("/workspace:{}", root.display()),
            format!("/workspace/nested:{}", nested_root.display()),
            format!("/m2:{}", cache_root.display()),
        ],
    )
    .unwrap();
    assert_eq!(
        map.to_daemon_from(&source, Path::new("/workspace/nested/../src/A.java"))
            .unwrap(),
        root.join("src/A.java")
    );
    assert_eq!(
        map.to_daemon_from(&source, Path::new("/workspace/../m2/lib.jar"))
            .unwrap(),
        cache_root.join("lib.jar")
    );
    assert_eq!(
        map.to_client_from(&source, &cache_root.join("lib.jar"))
            .unwrap(),
        Path::new("/m2/lib.jar")
    );
    let session = SessionPaths::attach_from(
        &source,
        map,
        PathBuf::from("/workspace/nested"),
        Path::new(".."),
        std::slice::from_ref(&root),
        &[cache_root.clone(), nested_root],
    )
    .unwrap();
    assert_eq!(session.root(), root);
    assert_eq!(
        session
            .client_target_from(&source, Path::new("../src/A.java"))
            .unwrap(),
        root.join("src/A.java")
    );
    assert_eq!(
        session
            .model_target_from(&source, &root, Path::new("../m2/lib.jar"))
            .unwrap(),
        cache_root.join("lib.jar")
    );
    assert_eq!(
        session
            .workspace_model_target_from(&source, &root, Path::new("src/A.java"))
            .unwrap(),
        root.join("src/A.java")
    );
    assert!(
        session
            .workspace_model_target_from(&source, &root, Path::new("../m2/lib.jar"))
            .is_err()
    );
    assert!(
        session
            .model_target_from(&source, &root, Path::new("../unmapped/lib.jar"))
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

#[test]
fn path_map_admission_uses_canonical_identity_and_rejects_shadowing() {
    use vlie_test_mocks::MemoryWorkspaceSource;
    let base = std::path::absolute("virtual-mapping").unwrap();
    let workspace = base.join("daemon");
    let library = base.join("library");
    let mut source = MemoryWorkspaceSource::new(&base);
    source.directory(workspace.join("nested"));
    source.directory(&library);
    source.file(base.join("file"), b"");
    source.link(base.join("alias"), &workspace);
    source.link(workspace.join("escape"), &library);
    source.link(workspace.join("dangling"), base.join("absent"));

    let client = base.join("client");
    let decl = |a: &Path, b: &Path| format!("{}:{}", a.display(), b.display());
    let declarations = [
        decl(&client, &workspace),
        decl(&client.join("nested"), &library),
    ];
    let map = PathMap::new_from(&source, &declarations).unwrap();
    assert!(!map.is_empty());
    assert_eq!(
        map.daemon_roots().collect::<Vec<_>>(),
        vec![library.as_path(), workspace.as_path()]
    );
    assert_eq!(
        map.to_daemon_from(&source, &client.join("nested/new.jar"))
            .unwrap(),
        library.join("new.jar")
    );
    assert_eq!(
        map.to_client_from(&source, &library.join("new.jar"))
            .unwrap(),
        client.join("nested/new.jar")
    );
    assert!(
        map.to_client_from(&source, &workspace.join("nested/A.java"))
            .is_err()
    );
    assert!(
        map.to_daemon_from(&source, &client.join("escape/new.jar"))
            .is_err()
    );
    assert!(
        map.to_daemon_from(&source, &client.join("dangling"))
            .is_err()
    );
    assert!(
        PathMap::new_from(
            &source,
            &[
                decl(&client, &workspace),
                decl(&client.join("other"), &base.join("alias"))
            ]
        )
        .is_err()
    );
    for invalid in [
        decl(&client, &base.join("file")),
        decl(&client, &base.join("missing")),
        decl(Path::new("relative"), &workspace),
        decl(&client.join("../bad"), &workspace),
        "invalid".into(),
    ] {
        assert!(PathMap::new_from(&source, &[invalid]).is_err());
    }
    assert!(
        SessionPaths::attach_from(
            &source,
            map.clone(),
            client.clone(),
            Path::new("."),
            std::slice::from_ref(&workspace),
            &[]
        )
        .is_err()
    );
    let session = SessionPaths::attach_from(
        &source,
        map,
        client,
        Path::new("."),
        std::slice::from_ref(&workspace),
        std::slice::from_ref(&library),
    )
    .unwrap();
    assert_eq!(
        session
            .client_target_from(&source, Path::new("src/A.java"))
            .unwrap(),
        workspace.join("src/A.java")
    );
    assert_eq!(
        session
            .model_target_from(&source, &workspace, Path::new("nested/new.jar"))
            .unwrap(),
        library.join("new.jar")
    );
    assert!(
        session
            .workspace_model_target_from(&source, &workspace, Path::new("nested/new.jar"))
            .is_err()
    );
    assert!(
        session
            .check_workspace_from(&source, &workspace.join("escape/A.jar"))
            .is_err()
    );
    assert!(
        session
            .check_target_from(&source, &library.join("new.jar"))
            .is_ok()
    );
    let local = PathMap::default();
    assert!(local.is_empty());
    assert_eq!(
        local
            .to_daemon_from(&source, &base.join("alias/new"))
            .unwrap(),
        workspace.join("new")
    );
    assert_eq!(
        local
            .to_client_from(&source, &base.join("alias/new"))
            .unwrap(),
        base.join("alias/new")
    );
}

#[test]
fn path_identity_contract_holds_for_memory_and_disk() {
    use std::io::ErrorKind;
    use vlie_core::path::canonical_target_from;
    use vlie_project_model::discovery::{DiskPathIdentitySource, PathIdentitySource};
    use vlie_test_mocks::MemoryWorkspaceSource;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let file = root.join("file");
    std::fs::write(&file, "content").unwrap();
    let mut memory = MemoryWorkspaceSource::new(&root);
    memory.file(&file, "content");
    for identity in [&memory as &dyn PathIdentitySource, &DiskPathIdentitySource] {
        assert_eq!(identity.canonicalize(&root).unwrap(), root);
        assert_eq!(identity.canonicalize(&file).unwrap(), file);
        assert!(identity.is_directory(&root));
        assert!(!identity.is_directory(&file));
        assert!(!identity.is_symlink(&file));
        identity.entry_exists(&file).unwrap();
        let missing = root.join("missing");
        assert_eq!(
            identity.entry_exists(&missing).unwrap_err().kind(),
            ErrorKind::NotFound
        );
        assert_eq!(canonical_target_from(identity, &missing).unwrap(), missing);
        assert!(canonical_target_from(identity, &root.join("missing/../file")).is_err());
        assert_eq!(identity.device_id(&root), identity.device_id(&file));
        let cwd = identity.current_dir().unwrap();
        assert_eq!(
            identity.absolute(Path::new("relative")).unwrap(),
            cwd.join("relative")
        );
    }

    #[cfg(unix)]
    {
        let alias = root.join("alias");
        let dangling = root.join("dangling");
        std::os::unix::fs::symlink(&file, &alias).unwrap();
        std::os::unix::fs::symlink("missing", &dangling).unwrap();
        memory.link(&alias, &file);
        memory.link(&dangling, "missing");
        for identity in [&memory as &dyn PathIdentitySource, &DiskPathIdentitySource] {
            assert!(identity.is_symlink(&alias));
            assert_eq!(identity.read_link(&alias).unwrap(), file);
            assert_eq!(identity.canonicalize(&alias).unwrap(), file);
            assert!(identity.is_symlink(&dangling));
            identity.entry_exists(&dangling).unwrap();
            assert!(canonical_target_from(identity, &dangling).is_err());
        }
    }
}
