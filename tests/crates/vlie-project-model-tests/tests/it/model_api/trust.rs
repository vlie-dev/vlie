// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use vlie_project_model::trust::{
    TRUST_FILE_NAME, TrustError, is_workspace_trusted_in, list_trusted_workspaces_in,
    revoke_workspace_in, trust_workspace_in,
};

#[test]
fn trust_grant_lookup_list_and_revoke_roundtrip() {
    let cfg = tempfile::tempdir().unwrap();
    let ws = tempfile::tempdir().unwrap();

    assert!(!is_workspace_trusted_in(ws.path(), Some(cfg.path())));
    assert!(
        list_trusted_workspaces_in(Some(cfg.path()))
            .unwrap()
            .is_empty()
    );

    let granted = trust_workspace_in(ws.path(), Some(cfg.path())).unwrap();
    assert!(is_workspace_trusted_in(ws.path(), Some(cfg.path())));
    assert!(is_workspace_trusted_in(&granted, Some(cfg.path())));
    assert!(is_workspace_trusted_in(
        &granted,
        Some(&cfg.path().join("."))
    ));
    assert!(
        list_trusted_workspaces_in(Some(&cfg.path().join("missing")))
            .unwrap()
            .is_empty()
    );

    // Re-trusting updates in place without creating duplicates.
    trust_workspace_in(ws.path(), Some(cfg.path())).unwrap();
    let listed = list_trusted_workspaces_in(Some(cfg.path())).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].root, granted);
    assert!(listed[0].trusted_at.ends_with('Z'));

    assert!(revoke_workspace_in(ws.path(), Some(cfg.path())).unwrap());
    assert!(!is_workspace_trusted_in(ws.path(), Some(cfg.path())));
    assert!(!revoke_workspace_in(ws.path(), Some(cfg.path())).unwrap());
    let mut files: Vec<_> = fs::read_dir(cfg.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    files.sort();
    assert_eq!(files, ["trust.lock", TRUST_FILE_NAME]);
}

#[test]
fn missing_config_dir_trusts_nothing_and_refuses_grant() {
    let ws = tempfile::tempdir().unwrap();
    assert!(!is_workspace_trusted_in(ws.path(), None));
    assert!(list_trusted_workspaces_in(None).unwrap().is_empty());
    assert!(matches!(
        trust_workspace_in(ws.path(), None),
        Err(TrustError::NoConfigDir)
    ));
    assert!(matches!(
        revoke_workspace_in(ws.path(), None),
        Err(TrustError::NoConfigDir)
    ));
}

#[test]
fn exact_root_only_nested_clone_and_sibling_clone_stay_untrusted() {
    let cfg = tempfile::tempdir().unwrap();
    let base = tempfile::tempdir().unwrap();
    let outer = base.path().join("outer");
    let nested = outer.join("nested-clone");
    let sibling = base.path().join("outer-second-clone");
    fs::create_dir_all(&nested).unwrap();
    fs::create_dir_all(&sibling).unwrap();

    trust_workspace_in(&outer, Some(cfg.path())).unwrap();
    assert!(is_workspace_trusted_in(&outer, Some(cfg.path())));
    assert!(
        !is_workspace_trusted_in(&nested, Some(cfg.path())),
        "a clone nested under a trusted root must need its own grant"
    );
    assert!(
        !is_workspace_trusted_in(&sibling, Some(cfg.path())),
        "a second clone of the same repository must need its own grant"
    );
}

#[cfg(unix)]
#[test]
fn symlink_to_untrusted_directory_is_untrusted_even_at_previously_trusted_path() {
    let cfg = tempfile::tempdir().unwrap();
    let base = tempfile::tempdir().unwrap();
    let trusted_path = base.path().join("workspace");
    let untrusted_target = base.path().join("untrusted");
    fs::create_dir_all(&trusted_path).unwrap();
    fs::create_dir_all(&untrusted_target).unwrap();

    trust_workspace_in(&trusted_path, Some(cfg.path())).unwrap();
    assert!(is_workspace_trusted_in(&trusted_path, Some(cfg.path())));

    // Replace the trusted path with a symlink to an untrusted directory.
    fs::remove_dir(&trusted_path).unwrap();
    std::os::unix::fs::symlink(&untrusted_target, &trusted_path).unwrap();
    assert!(
        !is_workspace_trusted_in(&trusted_path, Some(cfg.path())),
        "a symlink pointing to an untrusted target must never inherit trust"
    );

    // Conversely, a symlink pointing to a trusted real target resolves to that target.
    let real_trusted = base.path().join("real-trusted");
    fs::create_dir_all(&real_trusted).unwrap();
    trust_workspace_in(&real_trusted, Some(cfg.path())).unwrap();
    let link_to_trusted = base.path().join("link-to-trusted");
    std::os::unix::fs::symlink(&real_trusted, &link_to_trusted).unwrap();
    assert!(is_workspace_trusted_in(&link_to_trusted, Some(cfg.path())));
}

#[cfg(unix)]
#[test]
fn config_parent_is_resolved_after_following_a_directory_link() {
    let base = tempfile::tempdir().unwrap();
    let workspace = base.path().join("repo");
    let child = workspace.join("child");
    fs::create_dir_all(&child).unwrap();
    let link = base.path().join("link");
    std::os::unix::fs::symlink(&child, &link).unwrap();
    let config = link.join("../vlie");

    // Check a missing directory as well as a list already present on disk.
    assert!(matches!(
        trust_workspace_in(&workspace, Some(&config)),
        Err(TrustError::ConfigInsideWorkspace { .. })
    ));
    assert!(!workspace.join("vlie").exists());
    let outside = base.path().join("user-config");
    trust_workspace_in(&workspace, Some(&outside)).unwrap();
    fs::rename(outside, workspace.join("vlie")).unwrap();
    assert!(!is_workspace_trusted_in(&workspace, Some(&config)));
    assert!(matches!(
        revoke_workspace_in(&workspace, Some(&config)),
        Err(TrustError::ConfigInsideWorkspace { .. })
    ));
}

#[test]
fn unknown_fields_in_trust_toml_are_rejected() {
    let cfg = tempfile::tempdir().unwrap();
    let ws = tempfile::tempdir().unwrap();
    fs::write(
        cfg.path().join(TRUST_FILE_NAME),
        "unknown_key = true\n[[workspaces]]\nroot = \"/tmp\"\ntrusted_at = \"2026-01-01T00:00:00Z\"\n",
    )
    .unwrap();
    assert!(!is_workspace_trusted_in(ws.path(), Some(cfg.path())));
    assert!(matches!(
        list_trusted_workspaces_in(Some(cfg.path())),
        Err(TrustError::Parse { .. })
    ));
}

#[cfg(unix)]
#[test]
fn dangling_symlink_trust_file_and_symlinked_lock_are_rejected() {
    let base = tempfile::tempdir().unwrap();
    let ws = base.path().join("repo");
    fs::create_dir_all(&ws).unwrap();
    let cfg = base.path().join("cfg");
    fs::create_dir_all(&cfg).unwrap();

    // Dangling symlink at `<cfg>/trust.toml` pointing inside workspace.
    let dangling_target = ws.join("nonexistent-trust.toml");
    std::os::unix::fs::symlink(&dangling_target, cfg.join(TRUST_FILE_NAME)).unwrap();
    assert!(matches!(
        trust_workspace_in(&ws, Some(&cfg)),
        Err(TrustError::ConfigInsideWorkspace { .. })
    ));
    fs::remove_file(cfg.join(TRUST_FILE_NAME)).unwrap();

    // Symlinked `trust.lock` must be refused.
    let outside = base.path().join("victim.lock");
    std::os::unix::fs::symlink(&outside, cfg.join("trust.lock")).unwrap();
    assert!(matches!(
        trust_workspace_in(&ws, Some(&cfg)),
        Err(TrustError::Io(ref e)) if e.kind() == std::io::ErrorKind::PermissionDenied
    ));
}

#[test]
fn trust_store_updates_only_exact_roots_under_an_exclusive_lease() {
    use std::io::ErrorKind;
    use vlie_project_model::trust::*;
    use vlie_test_mocks::{MemoryTrustStore, MemoryWorkspaceSource};

    let base = std::path::absolute("virtual-trust-store").unwrap();
    let root = base.join("root");
    let child = root.join("child");
    let config = base.join("config");
    let path = config.join("trust.toml");
    let mut paths = MemoryWorkspaceSource::new(&base);
    paths.directory(&child);
    paths.directory(&config);
    let store = MemoryTrustStore::new(paths);
    assert!(
        !inspect_workspace_trust_from(&store, &root, Some(&config))
            .unwrap()
            .1
    );
    assert!(matches!(
        trust_workspace_in_from(&store, &root, None),
        Err(TrustError::NoConfigDir)
    ));
    assert!(
        list_trusted_workspaces_in_from(&store, None)
            .unwrap()
            .is_empty()
    );
    assert!(!revoke_workspace_in_from(&store, &root, Some(&config)).unwrap());
    assert_eq!(
        trust_workspace_in_from(&store, &root, Some(&config)).unwrap(),
        root
    );
    assert!(
        inspect_workspace_trust_from(&store, &root, Some(&config))
            .unwrap()
            .1
    );
    assert!(
        !inspect_workspace_trust_from(&store, &child, Some(&config))
            .unwrap()
            .1
    );
    *store.timestamp.borrow_mut() = "2027-01-02T02:00:00Z".into();
    trust_workspace_in_from(&store, &root, Some(&config)).unwrap();
    let entries = list_trusted_workspaces_in_from(&store, Some(&config)).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].trusted_at, "2027-01-02T02:00:00Z");

    let original = store.contents(&path).unwrap();
    store.lock_error.set(Some(ErrorKind::PermissionDenied));
    assert!(trust_workspace_in_from(&store, &child, Some(&config)).is_err());
    store.lock_error.set(None);
    store.write_error.set(Some(ErrorKind::StorageFull));
    assert!(revoke_workspace_in_from(&store, &root, Some(&config)).is_err());
    assert_eq!(store.contents(&path).unwrap(), original);
    store.write_error.set(None);
    store.read_error.set(Some(ErrorKind::PermissionDenied));
    assert!(inspect_workspace_trust_from(&store, &root, Some(&config)).is_err());
    assert!(trust_workspace_in_from(&store, &child, Some(&config)).is_err());
    store.read_error.set(None);
    store.denied.set(true);
    assert!(list_trusted_workspaces_in_from(&store, Some(&config)).is_err());
    store.denied.set(false);
    assert!(revoke_workspace_in_from(&store, &root, Some(&config)).unwrap());
    assert!(!revoke_workspace_in_from(&store, &root, Some(&config)).unwrap());
    store.insert(&path, "unexpected = true");
    assert!(matches!(
        list_trusted_workspaces_in_from(&store, Some(&config)),
        Err(TrustError::Parse { .. })
    ));
    assert!(trust_workspace_in_from(&store, &root, Some(&config)).is_err());
}

#[test]
fn trust_store_contract_holds_for_memory_and_disk() {
    use vlie_project_model::trust::{
        DiskTrustStore, TrustStore, inspect_workspace_trust_from, list_trusted_workspaces_in_from,
        revoke_workspace_in_from, trust_workspace_in_from,
    };
    use vlie_test_mocks::{MemoryTrustStore, MemoryWorkspaceSource};

    fn exercise(store: &impl TrustStore, root: &std::path::Path, config: &std::path::Path) {
        store.require_access().unwrap();
        let (path, trusted) = inspect_workspace_trust_from(store, root, Some(config)).unwrap();
        assert!(!trusted);
        assert!(!store.exists(&path));
        assert_eq!(
            trust_workspace_in_from(store, root, Some(config)).unwrap(),
            vlie_project_model::trust::strip_verbatim_prefix(root)
        );
        assert!(store.exists(&path));
        assert!(
            inspect_workspace_trust_from(store, root, Some(config))
                .unwrap()
                .1
        );
        // A second update acquires the lease released by the first one.
        trust_workspace_in_from(store, root, Some(config)).unwrap();
        let records = list_trusted_workspaces_in_from(store, Some(config)).unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(
            records[0].root,
            vlie_project_model::trust::strip_verbatim_prefix(root)
        );
        assert!(records[0].trusted_at.ends_with('Z'));
        assert!(revoke_workspace_in_from(store, root, Some(config)).unwrap());
        assert!(!revoke_workspace_in_from(store, root, Some(config)).unwrap());
        assert!(
            !inspect_workspace_trust_from(store, root, Some(config))
                .unwrap()
                .1
        );
    }

    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let root = base.join("workspace");
    let config = base.join("config");
    std::fs::create_dir(&root).unwrap();
    std::fs::create_dir(&config).unwrap();
    let mut paths = MemoryWorkspaceSource::new(&base);
    paths.directory(&root);
    paths.directory(&config);
    exercise(&MemoryTrustStore::new(paths), &root, &config);
    exercise(&DiskTrustStore, &root, &config);
}
