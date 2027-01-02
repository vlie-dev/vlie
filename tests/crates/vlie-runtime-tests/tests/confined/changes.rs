// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a confined worker changes in its workspace.

use std::fs;
use std::io::{ErrorKind, Read as _, Write as _};

use vlie_runtime::filesystem::*;

use crate::{area, listed};

#[test]
fn missing_directories_are_created_below_those_that_are_there() {
    let area = area();
    let root = area.workspace.path();
    create_directory(&root.join("a")).unwrap();
    let again = create_directory(&root.join("a")).unwrap_err();
    assert_eq!(again.kind(), ErrorKind::AlreadyExists);
    let missing = create_directory(&root.join("b/c")).unwrap_err();
    assert_eq!(missing.kind(), ErrorKind::NotFound);
    create_directories(&root.join("a/b/c")).unwrap();
    create_directories(&root.join("a/b/c")).unwrap();
    assert!(root.join("a/b/c").is_dir());

    fs::write(root.join("file"), b"keep").unwrap();
    for path in ["file", "file/below"] {
        assert!(create_directories(&root.join(path)).is_err(), "{path}");
    }
    assert_eq!(fs::read(root.join("file")).unwrap(), b"keep");
}

/// Two workers can need the same directory at the same time. Neither of them
/// fails because the other was first.
#[test]
fn directories_can_be_created_by_several_threads() {
    let area = area();
    for round in 0..50 {
        let path = area.workspace.path().join(format!("{round}/a/b/c"));
        let barrier = std::sync::Barrier::new(4);
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    barrier.wait();
                    create_directories(&path).unwrap();
                });
            }
        });
        assert!(path.is_dir());
    }
}

/// A new file is written from its start, and an old one keeps what the writer
/// leaves alone.
#[test]
fn a_writer_keeps_the_rest_of_an_old_file() {
    let area = area();
    let path = area.workspace.path().join("file");
    for open in [open_write, open_canonical_write] {
        open(&path).unwrap().write_all(b"long text").unwrap();
        let mut file = open(&path).unwrap();
        file.write_all(b"LONG").unwrap();
        let mut rest = String::new();
        file.read_to_string(&mut rest).unwrap();
        assert_eq!(rest, " text");
        drop(file);
        fs::remove_file(&path).unwrap();
    }
}

#[test]
fn a_rename_moves_a_file_between_directories() {
    let area = area();
    let root = area.workspace.path();
    fs::create_dir(root.join("a")).unwrap();
    fs::create_dir(root.join("b")).unwrap();
    let (from, to) = (root.join("a/file"), root.join("b/file"));
    for (content, rename) in [
        ("first", rename_workspace_file_no_replace as fn(_, _) -> _),
        ("second", rename_workspace_file),
    ] {
        fs::write(&from, content).unwrap();
        rename(&from, &to).unwrap();
        assert!(!from.exists());
        assert_eq!(fs::read_to_string(&to).unwrap(), content);
    }
    for rename in [rename_workspace_file, rename_workspace_file_no_replace] {
        let missing = rename(&from, &to).unwrap_err();
        assert_eq!(missing.kind(), ErrorKind::NotFound);
        let parent = rename(&to, &root.join("absent/file")).unwrap_err();
        assert_eq!(parent.kind(), ErrorKind::NotFound);
    }
    assert_eq!(fs::read(&to).unwrap(), b"second");
}

/// A rename needs rights on the two directories and none on the file, which a
/// user may have closed even to itself.
#[cfg(unix)]
#[test]
fn a_file_without_permissions_is_moved_replaced_and_seen() {
    use std::os::unix::fs::PermissionsExt as _;

    let area = area();
    let root = area.workspace.path();
    let closed = |name: &str, mode| {
        let path = root.join(name);
        fs::write(&path, name).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
        path
    };
    for mode in [0o000, 0o200] {
        let (from, to) = (closed("from", mode), root.join("to"));
        rename_workspace_file_no_replace(&from, &to).unwrap();
        rename_workspace_file(&closed("from", mode), &to).unwrap();
        assert_eq!(listed(root), ["to"]);
        assert!(workspace_file_exists(&to));
        assert_eq!(workspace_metadata(&to).unwrap().len(), 4);
        assert_eq!(
            open_read(&to).unwrap_err().kind(),
            ErrorKind::PermissionDenied
        );
        publish_workspace_file(&to, b"report").unwrap();
        let permissions = to.metadata().unwrap().permissions();
        assert_eq!(permissions.mode() & 0o777, mode, "still closed");
        assert_eq!(to.metadata().unwrap().len(), 6);
        fs::remove_file(&to).unwrap();
    }
}

#[test]
fn removals_take_what_they_name() {
    let area = area();
    let root = area.workspace.path();
    fs::create_dir_all(root.join("tree/a/b")).unwrap();
    fs::create_dir(root.join("tree/c")).unwrap();
    for file in ["file", "tree/1", "tree/a/2", "tree/a/b/3"] {
        fs::write(root.join(file), b"").unwrap();
    }
    assert!(remove_file(&root.join("tree")).is_err());
    for remove in [remove_directory, remove_directory_tree] {
        assert!(remove(&root.join("file")).is_err());
    }
    assert!(remove_directory(&root.join("tree")).is_err(), "not empty");
    assert_eq!(listed(&root.join("tree")), ["1", "a", "c"]);
    remove_file(&root.join("tree/1")).unwrap();
    remove_directory(&root.join("tree/c")).unwrap();
    remove_directory_tree(&root.join("tree")).unwrap();
    assert_eq!(listed(root), ["file"]);
    for remove in [remove_file, remove_directory, remove_directory_tree] {
        let error = remove(&root.join("absent")).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::NotFound);
    }
}

/// A tree that can't be removed to the end reports it, and what is above the
/// failure stays.
#[cfg(unix)]
#[test]
fn a_removal_that_stops_leaves_the_parents() {
    use std::os::unix::fs::PermissionsExt as _;

    let area = area();
    let closed = area.workspace.path().join("tree/closed");
    fs::create_dir_all(&closed).unwrap();
    fs::write(closed.join("file"), b"keep").unwrap();
    let tree = area.workspace.path().join("tree");
    for mode in [0o500, 0o300] {
        fs::set_permissions(&closed, fs::Permissions::from_mode(mode)).unwrap();
        let error = remove_directory_tree(&tree).unwrap_err();
        fs::set_permissions(&closed, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(error.kind(), ErrorKind::PermissionDenied, "{mode:o}");
        assert_eq!(fs::read(closed.join("file")).unwrap(), b"keep");
    }
    remove_directory_tree(&tree).unwrap();
}

/// A listing names the entries themselves, as the standalone one does.
#[cfg(unix)]
#[test]
fn a_listing_names_each_entry_with_its_own_kind() {
    use std::os::unix::fs::symlink;

    let area = area();
    for root in [area.workspace.path(), area.library.path()] {
        fs::write(root.join("file"), b"").unwrap();
        fs::create_dir(root.join("directory")).unwrap();
        vlie_runtime_tests::fifo(&root.join("fifo")).unwrap();
        symlink("file", root.join("link-1")).unwrap();
        symlink("directory", root.join("link-2")).unwrap();
        let mut entries: Vec<_> = read_directory(root)
            .unwrap()
            .into_iter()
            .map(|entry| (entry.name.into_string().unwrap(), entry.kind))
            .collect();
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        let expected = [
            ("directory", EntryKind::Directory),
            ("fifo", EntryKind::Other),
            ("file", EntryKind::File),
            ("link-1", EntryKind::Other),
            ("link-2", EntryKind::Other),
        ];
        assert_eq!(
            entries,
            expected.map(|(name, kind)| (name.to_owned(), kind))
        );
        assert!(read_directory(&root.join("directory")).unwrap().is_empty());
    }
}

/// A file name of Unix is any bytes, and comes back as they are.
#[cfg(target_os = "linux")]
#[test]
fn a_name_that_is_not_unicode_is_listed_and_removed() {
    use std::os::unix::ffi::OsStringExt as _;

    let area = area();
    let name = std::ffi::OsString::from_vec(b"a\xff".to_vec());
    let tree = area.workspace.path().join("tree");
    fs::create_dir(&tree).unwrap();
    create_new(&tree.join(&name)).unwrap();
    assert_eq!(read_directory(&tree).unwrap()[0].name, name);
    remove_directory_tree(&tree).unwrap();
    assert!(!tree.exists());
}

/// A directory whose entries can't all be read isn't taken for a shorter one.
#[cfg(target_os = "linux")]
#[test]
fn a_listing_that_fails_is_an_error() {
    use vlie_runtime_tests::faults::{Fault, failing};

    let area = area();
    let tree = area.workspace.path().join("tree");
    fs::create_dir(&tree).unwrap();
    fs::write(tree.join("file"), b"").unwrap();
    failing(&[Fault::new(libc::SYS_getdents64, libc::EIO)], || {
        let error = read_directory(&tree).unwrap_err();
        assert_eq!(error.raw_os_error(), Some(libc::EIO));
        let error = remove_directory_tree(&tree).unwrap_err();
        assert_eq!(error.raw_os_error(), Some(libc::EIO));
    });
    assert_eq!(listed(&tree), ["file"]);
}

/// A full disk leaves the directories that were there before.
#[cfg(target_os = "linux")]
#[test]
fn a_directory_that_cannot_be_created_is_an_error() {
    use vlie_runtime_tests::faults::{Fault, failing};

    let area = area();
    let root = area.workspace.path();
    fs::create_dir(root.join("a")).unwrap();
    failing(&[Fault::new(libc::SYS_mkdirat, libc::ENOSPC)], || {
        for create in [create_directory, create_directories] {
            let error = create(&root.join("a/b")).unwrap_err();
            assert_eq!(error.raw_os_error(), Some(libc::ENOSPC));
        }
        create_directories(&root.join("a")).unwrap();
    });
    assert!(listed(&root.join("a")).is_empty());
}

#[cfg(target_os = "linux")]
#[test]
fn a_refused_step_leaves_the_files_of_a_confined_process() {
    for check in [
        crate::disk_errors::check_refused_move,
        crate::disk_errors::check_undone_move,
        crate::disk_errors::check_failed_publication,
    ] {
        let area = area();
        check(area.workspace.path());
        assert!(listed(area.workspace.path()).is_empty());
    }
}
