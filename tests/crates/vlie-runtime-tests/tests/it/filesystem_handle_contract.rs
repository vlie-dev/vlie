// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::{self, Write as _};
use std::path::PathBuf;
#[cfg(unix)]
use std::path::Path;
use vlie_runtime::filesystem::*;
use vlie_runtime::filesystem::test_utils as platform;
use vlie_runtime::filesystem::test_utils::{walk, remove_tree};
use std::io::Read;

#[test]
fn authorized_handles_select_and_keep_the_open_object() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let scope = Scope::new(root.clone(), vec![]).unwrap();
    let path = root.join("source");
    let mut writer = scope.open(&path, Access::CreateNew, true).unwrap();
    writer.write_all(b"first").unwrap();
    drop(writer);
    let mut reader = scope.open(&path, Access::Read, false).unwrap();
    std::fs::remove_file(&path).unwrap();
    let recreated = std::fs::write(&path, b"second");
    #[cfg(unix)]
    recreated.as_ref().unwrap();
    #[cfg(windows)]
    if let Err(error) = &recreated {
        // Filesystems without POSIX delete semantics retain a
        // delete-pending name until the last handle closes.
        assert!(
            matches!(error.raw_os_error(), Some(5 | 32 | 303)),
            "{error}"
        );
    }
    let mut bytes = String::new();
    reader.read_to_string(&mut bytes).unwrap();
    assert_eq!(bytes, "first");
    drop(reader);
    if recreated.is_err() {
        std::fs::write(&path, b"second").unwrap();
    }
    assert_eq!(std::fs::read(&path).unwrap(), b"second");
    assert!(scope.open(&path, Access::CreateNew, true).is_err());
    assert!(scope.open(&path, Access::Directory, false).is_err());
    assert!(scope.open(&root, Access::Read, false).is_err());
    let directory = scope.open(&root, Access::Directory, false).unwrap();
    assert!(
        platform::read_entries(&directory)
            .unwrap()
            .iter()
            .any(|entry| entry.name == "source")
    );
    let absent = root.join("absent");
    scope
        .open(&absent, Access::Write, true)
        .unwrap()
        .write_all(b"write")
        .unwrap();
    assert_eq!(std::fs::read(&absent).unwrap(), b"write");
}

#[test]
fn authorized_handles_reject_replaced_components() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let workspace = root.join("workspace");
    let outside = root.join("outside");
    std::fs::create_dir(&workspace).unwrap();
    std::fs::create_dir(&outside).unwrap();
    let scope = Scope::new(workspace.clone(), vec![]).unwrap();
    let parent = workspace.join("sub");
    std::fs::create_dir(&parent).unwrap();
    let target = parent.join("source");
    std::fs::write(&target, b"inside").unwrap();
    std::fs::write(outside.join("source"), b"outside").unwrap();
    let (grant, relative) = scope.select(&target, false).unwrap();
    std::fs::remove_dir_all(&parent).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, &parent).unwrap();
    #[cfg(windows)]
    {
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(temp.path().join("workspace").join("sub"))
            .arg(temp.path().join("outside"))
            .status()
            .unwrap();
        assert!(status.success());
    }
    assert!(walk(grant.test_handle(), &relative, Access::Read).is_err());
    assert!(
        scope
            .open(&parent.join("new"), Access::CreateNew, true)
            .is_err()
    );
    assert!(!outside.join("new").exists());
}

#[test]
fn authorized_handles_reject_parent_traversal() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let root = base.join("workspace");
    std::fs::create_dir_all(root.join("sub")).unwrap();
    std::fs::write(root.join("source"), b"inside").unwrap();
    std::fs::write(base.join("outside"), b"outside").unwrap();
    let scope = Scope::new(root.clone(), vec![]).unwrap();

    // Preserve the literal parent component even in Windows verbatim
    // paths, where PathBuf::join normalizes parent traversal.
    let with_parent = |suffix: &str| {
        let mut path = root.as_os_str().to_os_string();
        path.push(std::path::MAIN_SEPARATOR_STR);
        path.push(suffix.replace('/', std::path::MAIN_SEPARATOR_STR));
        PathBuf::from(path)
    };
    for path in [with_parent("sub/../source"), with_parent("../outside")] {
        assert_eq!(
            scope.open(&path, Access::Read, false).unwrap_err().kind(),
            io::ErrorKind::InvalidInput,
        );
        assert_eq!(
            probe(&scope, &path, false).unwrap_err().kind(),
            io::ErrorKind::InvalidInput,
        );
    }
    let absent = with_parent("sub/../new");
    assert!(scope.open(&absent, Access::CreateNew, true).is_err());
    assert!(!root.join("new").exists());
}

#[cfg(unix)]
#[test]
fn authorized_handles_traverse_search_only_directories() {
    use std::os::unix::fs::PermissionsExt;

    struct RestoreMode(PathBuf);
    impl Drop for RestoreMode {
        fn drop(&mut self) {
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o700));
        }
    }

    let temp = tempfile::tempdir().unwrap();
    let ancestor = temp.path().canonicalize().unwrap().join("ancestor");
    let root = ancestor.join("workspace");
    let nested = root.join("search-only");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::write(nested.join("source"), b"inside").unwrap();
    let _ancestor_mode = RestoreMode(ancestor.clone());
    let _nested_mode = RestoreMode(nested.clone());
    for path in [&ancestor, &nested] {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o311)).unwrap();
    }

    let scope = Scope::new(root.clone(), vec![]).unwrap();
    let path = nested.join("source");
    let mut bytes = Vec::new();
    scope
        .open(&path, Access::Read, false)
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    assert_eq!(bytes, b"inside");
    assert!(probe(&scope, &path, false).unwrap());
    assert!(probe(&scope, &nested, false).unwrap());
    let new = nested.join("new");
    scope
        .open(&new, Access::CreateNew, true)
        .unwrap()
        .write_all(b"new")
        .unwrap();
    assert_eq!(std::fs::read(&new).unwrap(), b"new");
    let root_directory = scope.open(&root, Access::Directory, false).unwrap();
    assert!(
        platform::read_entries(&root_directory)
            .unwrap()
            .iter()
            .any(|entry| entry.name == "search-only")
    );
}

#[test]
fn authorized_cleanup_unlinks_special_entries_without_following_them() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let root = base.join("workspace");
    let outside = base.join("outside");
    let run = root.join("run");
    std::fs::create_dir_all(&run).unwrap();
    std::fs::create_dir(&outside).unwrap();
    let marker = outside.join("keep");
    std::fs::write(&marker, b"outside").unwrap();
    let backup = run.join("backup");
    std::fs::write(&backup, b"backup").unwrap();
    let mut permissions = backup.metadata().unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&backup, permissions).unwrap();
    let link = run.join("link");
    #[cfg(unix)]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::net::UnixListener;

        std::os::unix::fs::symlink(&outside, &link).unwrap();
        let fifo = CString::new(run.join("fifo").as_os_str().as_bytes()).unwrap();
        // SAFETY: the path is a live NUL-terminated string.
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        let _socket = UnixListener::bind(run.join("socket")).unwrap();
    }
    #[cfg(windows)]
    {
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(temp.path().join("workspace").join("run").join("link"))
            .arg(temp.path().join("outside"))
            .status()
            .unwrap();
        assert!(status.success());
    }
    assert!(link.exists());
    let scope = Scope::new(root, vec![]).unwrap();
    let (parent, name) = scope.parent(&run, true).unwrap();
    remove_tree(&parent, &name).unwrap();
    assert!(!run.exists());
    assert_eq!(std::fs::read(marker).unwrap(), b"outside");
}

#[cfg(unix)]
#[test]
fn authorized_handles_reject_fifo_and_socket_after_parent_lookup() {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::net::UnixListener;

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let scope = Scope::new(root.clone(), vec![]).unwrap();
    let path = root.join("source");
    std::fs::write(&path, b"inside").unwrap();
    let (parent, name) = scope.parent(&path, false).unwrap();
    std::fs::remove_file(&path).unwrap();
    let fifo = CString::new(path.as_os_str().as_bytes()).unwrap();
    // SAFETY: the path is a live NUL-terminated string.
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
    assert!(platform::open_relative(&parent, &name, Access::Read).is_err());
    assert!(probe(&scope, &path, false).is_err());
    assert!(platform::open_at(&parent, &name, Access::Read).is_err());
    assert!(platform::open_at(&parent, &name, Access::Write).is_err());
    std::fs::remove_file(&path).unwrap();
    let _socket = UnixListener::bind(&path).unwrap();
    assert!(platform::open_relative(&parent, &name, Access::Read).is_err());
    assert!(open_read(Path::new("/dev/null")).is_err());
}

#[test]
fn rename_workspace_file_no_replace_refuses_existing_target_and_moves_absent() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let src = root.join("src.java");
    let existing = root.join("existing.java");
    let moved = root.join("moved.java");
    std::fs::write(&src, b"source").unwrap();
    std::fs::write(&existing, b"keep").unwrap();

    let scope = Scope::new(root.clone(), vec![]).unwrap();
    let (from_parent, from_name) = scope.parent(&src, true).unwrap();
    let (to_parent, to_name) = scope.parent(&existing, true).unwrap();
    let err = platform::rename_file_no_replace(&from_parent, &from_name, &to_parent, &to_name)
        .unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(std::fs::read(&src).unwrap(), b"source");
    assert_eq!(std::fs::read(&existing).unwrap(), b"keep");

    let (moved_parent, moved_name) = scope.parent(&moved, true).unwrap();
    platform::rename_file_no_replace(&from_parent, &from_name, &moved_parent, &moved_name)
        .unwrap();
    assert!(!src.exists());
    assert_eq!(std::fs::read(&moved).unwrap(), b"source");

    let err = rename_workspace_file_no_replace(&moved, &existing).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(std::fs::read(&existing).unwrap(), b"keep");
    let moved_again = root.join("moved_again.java");
    rename_workspace_file_no_replace(&moved, &moved_again).unwrap();
    assert!(!moved.exists());
    assert_eq!(std::fs::read(&moved_again).unwrap(), b"source");
}

#[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
#[test]
fn exclusive_rename_refuses_a_late_destination() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let parent = platform::open_root(&root).unwrap();
    let source = root.join("source");
    let target = root.join("target");
    std::fs::write(&source, b"source").unwrap();

    assert!(!target.exists());
    std::fs::write(&target, b"late destination").unwrap();
    let error = platform::rename_exclusive(&parent, "source", &parent, "target").unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(std::fs::read(&source).unwrap(), b"source");
    assert_eq!(std::fs::read(&target).unwrap(), b"late destination");

    let error = platform::rename_exclusive(rustix::fs::CWD, &source, rustix::fs::CWD, &target)
        .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(std::fs::read(&source).unwrap(), b"source");
    assert_eq!(std::fs::read(&target).unwrap(), b"late destination");

    std::fs::remove_file(&target).unwrap();
    platform::rename_exclusive(&parent, "source", &parent, "target").unwrap();
    assert!(!source.exists());
    assert_eq!(std::fs::read(&target).unwrap(), b"source");
    platform::rename_exclusive(rustix::fs::CWD, &target, rustix::fs::CWD, &source).unwrap();
    assert!(!target.exists());
    assert_eq!(std::fs::read(&source).unwrap(), b"source");
}
