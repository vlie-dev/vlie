// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Confined reader checks in a process with its own filesystem policy.

use vlie_test_support as _;

use std::{fs, io::ErrorKind, path::Path};

use vlie_vfs::{DiskRead, Vfs, read_bytes};

#[test]
fn both_readers_enforce_workspace_and_library_grants() {
    let workspace = tempfile::tempdir().unwrap();
    let library = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let root = workspace.path().canonicalize().unwrap();
    let library_root = library.path().canonicalize().unwrap();
    let outside_file = outside.path().canonicalize().unwrap().join("Outside.java");
    let java = root.join("A.java");
    let kotlin = library_root.join("K.kt");
    fs::write(&java, "class A {}").unwrap();
    fs::write(&kotlin, "class K").unwrap();
    fs::write(&outside_file, "class Outside {}").unwrap();

    // Installing the worker policy is process-wide. This integration binary
    // has just this one test so it cannot affect unconfined reader tests.
    vlie_common::filesystem::install(root.clone(), vec![library_root]).unwrap();
    let reader = Vfs::new().disk_reader();
    for (path, text) in [(&java, "class A {}"), (&kotlin, "class K")] {
        assert_eq!(read_bytes(path).unwrap(), text.as_bytes());
        assert!(matches!(
            reader.read(path).unwrap(),
            DiskRead::Loaded { content, .. } if content.as_ref() == text
        ));
    }
    let refused = |path: &Path| {
        assert_eq!(
            read_bytes(path).unwrap_err().kind(),
            ErrorKind::PermissionDenied
        );
        assert_eq!(
            reader.read(path).unwrap_err().kind(),
            ErrorKind::PermissionDenied
        );
    };
    refused(&outside_file);
    #[cfg(unix)]
    {
        let link = root.join("Outside.java");
        std::os::unix::fs::symlink(outside_file, &link).unwrap();
        refused(&link);
    }
}
