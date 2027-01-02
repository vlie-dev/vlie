// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};

use vlie_runtime::filesystem::*;
#[cfg(unix)]
use vlie_runtime_tests::fifo;

use crate::{area, link_directory};

fn lists(directory: &Path, name: &str) -> bool {
    let entries = read_directory(directory).unwrap();
    entries.iter().any(|entry| entry.name == name)
}

#[test]
fn authorized_handles_select_and_keep_the_open_object() {
    let area = area();
    let root = area.workspace.path();
    let path = root.join("source");
    let mut writer = create_new(&path).unwrap();
    writer.write_all(b"first").unwrap();
    drop(writer);
    let mut reader = open_read(&path).unwrap();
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
    assert!(create_new(&path).is_err());
    assert!(open_workspace_directory(&path).is_err());
    assert!(open_read(root).is_err());
    assert!(open_workspace_directory(root).is_ok());
    assert!(lists(root, "source"));
    let absent = root.join("absent");
    open_write(&absent).unwrap().write_all(b"write").unwrap();
    assert_eq!(std::fs::read(&absent).unwrap(), b"write");
}

#[test]
fn authorized_handles_reject_replaced_components() {
    let area = area();
    let parent = area.workspace.path().join("sub");
    let outside = area.outside.path();
    std::fs::create_dir(&parent).unwrap();
    let target = parent.join("source");
    std::fs::write(&target, b"inside").unwrap();
    std::fs::write(outside.join("source"), b"outside").unwrap();
    assert!(read_path_exists(&target).unwrap());
    std::fs::remove_dir_all(&parent).unwrap();
    link_directory(outside, &parent);
    assert!(target.exists(), "the link leads to another file");
    assert!(open_read(&target).is_err());
    assert!(create_new(&parent.join("new")).is_err());
    assert!(!outside.join("new").exists());
}

#[test]
fn authorized_handles_reject_parent_traversal() {
    let area = area();
    let root = area.workspace.path();
    std::fs::create_dir(root.join("sub")).unwrap();
    std::fs::write(root.join("source"), b"inside").unwrap();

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
            open_read(&path).unwrap_err().kind(),
            io::ErrorKind::InvalidInput,
        );
        assert_eq!(
            read_path_exists(&path).unwrap_err().kind(),
            io::ErrorKind::InvalidInput,
        );
    }
    let absent = with_parent("sub/../new");
    assert!(create_new(&absent).is_err());
    assert!(!root.join("new").exists());
}

/// An ancestor of a grant, and a directory below it, can be open to those who
/// know the names in it and closed to those who would list it.
#[cfg(unix)]
#[test]
fn authorized_handles_traverse_search_only_directories() {
    use std::os::unix::fs::PermissionsExt;
    use vlie_runtime_tests::{is_child, run_again};

    struct RestoreMode(PathBuf);
    impl Drop for RestoreMode {
        fn drop(&mut self) {
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o700));
        }
    }

    // The scope of this process has other ancestors.
    if !is_child() {
        run_again(
            "filesystem_handle_contract::authorized_handles_traverse_search_only_directories",
            |_| {},
        );
        return;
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

    install(root.clone(), vec![]).unwrap();
    let path = nested.join("source");
    let mut bytes = Vec::new();
    open_read(&path).unwrap().read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes, b"inside");
    assert!(read_path_exists(&path).unwrap());
    assert!(read_path_exists(&nested).unwrap());
    let new = nested.join("new");
    create_new(&new).unwrap().write_all(b"new").unwrap();
    assert_eq!(std::fs::read(&new).unwrap(), b"new");
    assert!(lists(&root, "search-only"));
    let unlisted = read_directory(&nested).unwrap_err();
    assert_eq!(unlisted.kind(), io::ErrorKind::PermissionDenied);
}

#[test]
fn authorized_cleanup_unlinks_special_entries_without_following_them() {
    let area = area();
    let outside = area.outside.path();
    let run = area.workspace.path().join("run");
    std::fs::create_dir(&run).unwrap();
    let marker = outside.join("keep");
    std::fs::write(&marker, b"outside").unwrap();
    let backup = run.join("backup");
    std::fs::write(&backup, b"backup").unwrap();
    let mut permissions = backup.metadata().unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&backup, permissions).unwrap();
    let link = run.join("link");
    link_directory(outside, &link);
    #[cfg(unix)]
    {
        fifo(&run.join("fifo")).unwrap();
        let _socket = std::os::unix::net::UnixListener::bind(run.join("socket")).unwrap();
    }
    assert!(link.exists());
    remove_directory_tree(&run).unwrap();
    assert!(!run.exists());
    assert_eq!(std::fs::read(marker).unwrap(), b"outside");
}

#[cfg(unix)]
#[test]
fn authorized_handles_reject_fifo_and_socket_after_parent_lookup() {
    use std::os::unix::net::UnixListener;

    let area = area();
    let path = area.workspace.path().join("source");
    std::fs::write(&path, b"inside").unwrap();
    assert!(open_read(&path).is_ok());
    for socket in [false, true] {
        std::fs::remove_file(&path).unwrap();
        let _socket = socket.then(|| UnixListener::bind(&path).unwrap());
        if !socket {
            fifo(&path).unwrap();
        }
        for open in [
            open_read,
            open_read_no_follow,
            open_canonical_read,
            open_write,
            open_workspace_directory,
        ] {
            let error = open(&path).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        }
        assert!(read_path_exists(&path).is_err());
        assert!(read_metadata(&path).is_err());
        assert!(!workspace_file_exists(&path));
    }
}

/// A file that another program puts in place of a FIFO and back while the
/// worker opens it: the worker gets the file or an error, and never waits.
#[cfg(any(target_os = "linux", target_vendor = "apple"))]
#[test]
fn a_file_swapped_for_a_fifo_is_opened_or_refused() {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    use std::sync::atomic::{AtomicBool, Ordering};

    let area = area();
    let (path, other) = (
        area.workspace.path().join("source"),
        area.workspace.path().join("other"),
    );
    std::fs::write(&path, b"inside").unwrap();
    fifo(&other).unwrap();
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !done.load(Ordering::Relaxed) {
                renameat_with(CWD, &path, CWD, &other, RenameFlags::EXCHANGE).unwrap();
            }
        });
        let (mut opened, mut refused) = (0, 0);
        crate::until_won(|| {
            for open in [open_read, open_write] {
                match open(&path) {
                    Ok(mut file) => {
                        let mut text = String::new();
                        file.read_to_string(&mut text).unwrap();
                        assert_eq!(text, "inside");
                        opened += 1;
                    }
                    Err(error) => {
                        assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{error}");
                        refused += 1;
                    }
                }
            }
            opened > 50 && refused > 50
        });
        done.store(true, Ordering::Relaxed);
    });
    assert_eq!(crate::listed(area.workspace.path()), ["other", "source"]);
}

#[test]
fn rename_workspace_file_no_replace_refuses_existing_target_and_moves_absent() {
    let area = area();
    let root = area.workspace.path();
    let src = root.join("src.java");
    let existing = root.join("existing.java");
    let moved = root.join("moved.java");
    std::fs::write(&src, b"source").unwrap();
    std::fs::write(&existing, b"keep").unwrap();

    let err = rename_workspace_file_no_replace(&src, &existing).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(std::fs::read(&src).unwrap(), b"source");
    assert_eq!(std::fs::read(&existing).unwrap(), b"keep");

    rename_workspace_file_no_replace(&src, &moved).unwrap();
    assert!(!src.exists());
    assert_eq!(std::fs::read(&moved).unwrap(), b"source");
}

/// Several moves can find the same name free. One of them gets it, and the
/// files of the others stay.
#[test]
fn of_several_moves_to_one_name_one_succeeds() {
    let area = area();
    let root = area.workspace.path();
    for round in 0..50 {
        let to = root.join(format!("to-{round}"));
        let barrier = std::sync::Barrier::new(3);
        let results = std::thread::scope(|scope| {
            [0, 1, 2]
                .map(|index| {
                    let from = root.join(format!("from-{index}"));
                    std::fs::write(&from, index.to_string()).unwrap();
                    let (to, barrier) = (&to, &barrier);
                    scope.spawn(move || {
                        barrier.wait();
                        rename_workspace_file_no_replace(&from, to)
                    })
                })
                .map(|moved| moved.join().unwrap())
        });
        let winners: Vec<_> = (0..3).filter(|&index| results[index].is_ok()).collect();
        assert_eq!(winners.len(), 1);
        let content = std::fs::read_to_string(&to).unwrap();
        assert_eq!(content, winners[0].to_string());
        for index in 0..3 {
            let from = root.join(format!("from-{index}"));
            assert_eq!(from.exists(), index != winners[0]);
        }
        for error in results.into_iter().filter_map(Result::err) {
            assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        }
    }
}

/// Where a file can't get a second name the move is one exclusive rename.
#[cfg(target_os = "linux")]
#[test]
fn exclusive_rename_refuses_a_late_destination() {
    let area = area();
    crate::disk_errors::check_exclusive_rename(area.workspace.path());
}
