// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_runtime::filesystem::{Access, Destination, Scope};
#[cfg(unix)]
use std::io;

#[test]
fn publication_stays_in_the_opened_parent_when_its_name_is_replaced() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let root = base.join("workspace");
    let parent = root.join("sub");
    let moved = root.join("moved");
    std::fs::create_dir_all(&parent).unwrap();
    let scope = Scope::new(root, vec![]).unwrap();
    let destination = Destination::confined(&scope, &parent.join("report")).unwrap();
    // Windows refuses to rename a directory some filesystems hold open.
    if std::fs::rename(&parent, &moved).is_err() {
        return;
    }
    std::fs::create_dir(&parent).unwrap();

    destination.publish(b"report").unwrap();
    assert_eq!(std::fs::read(moved.join("report")).unwrap(), b"report");
    assert!(!parent.join("report").exists());
}

#[test]
fn confined_publication_replaces_a_file_a_reader_holds_open() {
    use std::io::Read as _;

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let scope = Scope::new(root.clone(), vec![]).unwrap();
    let report = root.join("report");
    std::fs::write(&report, b"previous report").unwrap();
    let mut reader = scope.open(&report, Access::Read, false).unwrap();

    let destination = Destination::confined(&scope, &report).unwrap();
    destination.publish(b"new report").unwrap();
    assert_eq!(std::fs::read(&report).unwrap(), b"new report");
    let mut previous = Vec::new();
    reader.read_to_end(&mut previous).unwrap();
    assert_eq!(previous, b"previous report");
}

#[cfg(unix)]
#[test]
fn confined_publication_refuses_a_late_fifo_without_blocking() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let scope = Scope::new(root.clone(), vec![]).unwrap();
    let report = root.join("report");
    let destination = Destination::confined(&scope, &report).unwrap();
    let status = std::process::Command::new("mkfifo")
        .arg(&report)
        .status()
        .unwrap();
    assert!(status.success());

    assert_eq!(
        destination.publish(b"report").unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
}

#[cfg(unix)]
#[test]
fn confined_publication_refuses_a_linked_destination() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let root = base.join("workspace");
    std::fs::create_dir(&root).unwrap();
    let outside = base.join("outside");
    std::fs::write(&outside, b"keep").unwrap();
    let scope = Scope::new(root.clone(), vec![]).unwrap();
    let report = root.join("report");
    let destination = Destination::confined(&scope, &report).unwrap();
    std::os::unix::fs::symlink(&outside, &report).unwrap();

    assert_eq!(
        destination.publish(b"report").unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
    assert_eq!(std::fs::read(&outside).unwrap(), b"keep");
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
}
