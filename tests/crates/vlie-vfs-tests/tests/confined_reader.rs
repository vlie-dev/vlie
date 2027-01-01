// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Confined reader checks in a process with its own filesystem policy.

use vlie_test_support as _;

use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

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
    vlie_runtime::filesystem::install(root.clone(), vec![library_root]).unwrap();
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
    assert_eq!(
        Vfs::new().read_for_edit(&kotlin).unwrap_err().kind(),
        ErrorKind::PermissionDenied
    );
    let parent = root.join("src");
    fs::create_dir(&parent).unwrap();
    let mut traversal = parent.as_os_str().to_os_string();
    traversal.push(std::path::MAIN_SEPARATOR_STR);
    traversal.push("..");
    traversal.push(std::path::MAIN_SEPARATOR_STR);
    traversal.push("A.java");
    let traversal = PathBuf::from(traversal);
    assert_eq!(
        read_bytes(&traversal).unwrap_err().kind(),
        ErrorKind::InvalidInput
    );
    assert_eq!(
        reader.read(&traversal).unwrap_err().kind(),
        ErrorKind::InvalidInput
    );
    assert_eq!(
        Vfs::new().read_for_edit(&traversal).unwrap_err().kind(),
        ErrorKind::InvalidInput
    );
    let source = parent.join("Outside.java");
    fs::write(&source, "class Inside {}").unwrap();
    assert!(reader.read(&source).is_ok());
    fs::remove_dir_all(&parent).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(outside_file.parent().unwrap(), &parent).unwrap();
        assert!(read_bytes(&source).is_err());
        assert!(reader.read(&source).is_err());
    }
    #[cfg(windows)]
    {
        match std::os::windows::fs::symlink_dir(outside_file.parent().unwrap(), &parent) {
            Ok(()) => {
                assert!(read_bytes(&source).is_err());
                assert!(reader.read(&source).is_err());
            }
            Err(error) if error.raw_os_error() == Some(1314) => {}
            Err(error) => panic!("{error}"),
        }
    }
    #[cfg(unix)]
    {
        let link = root.join("Outside.java");
        std::os::unix::fs::symlink(outside_file, &link).unwrap();
        refused(&link);
    }
}
