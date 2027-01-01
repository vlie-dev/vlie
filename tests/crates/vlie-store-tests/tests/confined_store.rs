// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A confined worker cannot open LMDB through a pathname supplied by a request.

use vlie_test_support as _;

#[test]
fn confined_worker_refuses_store_access_before_touching_paths() {
    use std::{fs, io::ErrorKind, time::Duration};
    use vlie_store::{Checkout, LeaseKind, Store, StoreError, clear, compact, inspect};

    let workspace = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let root = workspace.path().canonicalize().unwrap();
    let outside = outside.path().canonicalize().unwrap();
    let existing = outside.join("existing");
    let data = {
        let store = Store::shared(&existing).unwrap();
        store.path().join("data.mdb")
    };
    let original = fs::read(&data).unwrap();
    let missing = outside.join("missing");
    let inside = root.join("cache");
    let retained = outside.join("a".repeat(64)).join("b".repeat(16));
    let checkout = Checkout::new(&root);

    vlie_runtime::filesystem::install(root.clone(), vec![]).unwrap();

    for error in [
        Store::shared(&existing).unwrap_err(),
        Store::open_lease(&missing, LeaseKind::Session).unwrap_err(),
        Store::shared(&inside).unwrap_err(),
        Store::open_worktree(&retained, &checkout).unwrap_err(),
        inspect(&existing).unwrap_err(),
        compact(&existing).unwrap_err(),
        clear(&existing).unwrap_err(),
    ] {
        assert!(
            matches!(error, StoreError::Io(ref io) if io.kind() == ErrorKind::PermissionDenied)
        );
    }
    assert!(Store::live_reader(&existing).is_none());
    Store::remove_project_keyed_stores(&outside, &root, Duration::ZERO);
    Store::remove_legacy_workspace_store(&root);
    assert_eq!(fs::read(data).unwrap(), original);
    assert!(!missing.exists());
    assert!(!inside.exists());
    assert!(!retained.parent().unwrap().exists());
}
