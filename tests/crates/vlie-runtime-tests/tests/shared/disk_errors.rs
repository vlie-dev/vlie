// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Changes of a workspace where the system refuses one of the steps. A
//! standalone process and a confined one go through them alike, so the tests of
//! both call these checks, each with an empty directory it may write in.

use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use vlie_runtime::filesystem::{
    publish_workspace_file, rename_workspace_file_no_replace as move_new,
};
use vlie_runtime_tests::faults::{Fault, failing};

/// What systems answer where a file can't get a second name: FAT and a file of
/// another owner, network filesystems, file servers without the operation, two
/// mounts of one filesystem, and a file with as many names as it can have.
const NO_LINKS: [i32; 5] = [
    libc::EPERM,
    libc::EOPNOTSUPP,
    libc::ENOSYS,
    libc::EXDEV,
    libc::EMLINK,
];

/// The names in `dir`, in order.
pub fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// A move without hard links still moves the file, and still takes no name
/// that is in use, also one that appeared after the caller looked.
pub fn check_exclusive_rename(root: &Path) {
    let (from, to) = (root.join("from"), root.join("to"));
    for error in NO_LINKS {
        fs::write(&from, b"source").unwrap();
        fs::write(&to, b"late").unwrap();
        let links = [Fault::new(libc::SYS_linkat, error)];
        let refused = failing(&links, || move_new(&from, &to)).unwrap_err();
        assert_eq!(refused.kind(), ErrorKind::AlreadyExists, "{error}");
        assert_eq!(fs::read(&from).unwrap(), b"source");
        assert_eq!(fs::read(&to).unwrap(), b"late");

        fs::remove_file(&to).unwrap();
        failing(&links, || move_new(&from, &to)).unwrap();
        assert_eq!(names(root), ["to"], "{error}");
        assert_eq!(fs::read(&to).unwrap(), b"source");
        fs::remove_file(&to).unwrap();
    }
}

/// Without links and without an exclusive rename a move can't be safe, so it
/// fails, and so does one that is refused for another reason.
pub fn check_refused_move(root: &Path) {
    let (from, to) = (root.join("from"), root.join("to"));
    fs::write(&from, b"source").unwrap();
    for (faults, error) in [
        (
            vec![
                Fault::new(libc::SYS_linkat, libc::EPERM),
                Fault::new(libc::SYS_renameat2, libc::EINVAL),
            ],
            libc::EINVAL,
        ),
        (
            vec![
                Fault::new(libc::SYS_linkat, libc::EXDEV),
                Fault::new(libc::SYS_renameat2, libc::EXDEV),
            ],
            libc::EXDEV,
        ),
        (
            vec![Fault::new(libc::SYS_linkat, libc::ENOSPC)],
            libc::ENOSPC,
        ),
    ] {
        let refused = failing(&faults, || move_new(&from, &to)).unwrap_err();
        assert_eq!(refused.raw_os_error(), Some(error));
        assert_eq!(names(root), ["from"]);
    }
    fs::remove_file(from).unwrap();
}

/// A move whose old name can't be taken away is undone. When that fails too,
/// the error says that both names are there.
pub fn check_undone_move(root: &Path) {
    let (old, new) = (root.join("old"), root.join("new"));
    for directory in [&old, &new] {
        fs::create_dir(directory).unwrap();
    }
    let (from, to) = (old.join("file"), new.join("file"));
    fs::write(&from, b"source").unwrap();
    fs::set_permissions(&old, fs::Permissions::from_mode(0o500)).unwrap();
    let undone = move_new(&from, &to);
    fs::set_permissions(&old, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(undone.unwrap_err().kind(), ErrorKind::PermissionDenied);
    assert!(names(&new).is_empty());

    let stuck = [Fault::new(libc::SYS_unlinkat, libc::EACCES)];
    let error = failing(&stuck, || move_new(&from, &to)).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::PermissionDenied);
    assert!(error.raw_os_error().is_none(), "it tells of both: {error}");
    for path in [&from, &to] {
        assert_eq!(fs::read(path).unwrap(), b"source");
    }
    fs::remove_dir_all(old).unwrap();
    fs::remove_dir_all(new).unwrap();
}

/// A report that can't be written, or can't get the permissions of the one it
/// replaces, leaves that one as it was.
pub fn check_failed_publication(root: &Path) {
    let report = root.join("report");
    fs::write(&report, b"old").unwrap();
    for (call, error) in [
        (libc::SYS_write, libc::ENOSPC),
        (libc::SYS_fchmod, libc::EPERM),
    ] {
        let result = failing(&[Fault::new(call, error)], || {
            publish_workspace_file(&report, b"new")
        });
        assert_eq!(result.unwrap_err().raw_os_error(), Some(error));
        assert_eq!(fs::read(&report).unwrap(), b"old");
        assert_eq!(names(root), ["report"]);
    }
    fs::remove_file(report).unwrap();
}
