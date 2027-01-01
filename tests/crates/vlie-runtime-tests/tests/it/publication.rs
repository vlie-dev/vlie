// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt as _;
use vlie_runtime::filesystem::publish_workspace_file;

#[test]
fn replacement_keeps_the_previous_file_intact() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("report.json");
    publish_workspace_file(&path, b"previous report").unwrap();
    let previous = directory.path().join("previous.json");
    std::fs::hard_link(&path, &previous).unwrap();

    publish_workspace_file(&path, b"new report").unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"new report");
    assert_eq!(std::fs::read(&previous).unwrap(), b"previous report");
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 2);
}

#[test]
fn replacement_leaves_an_open_reader_its_report() {
    use std::io::Read as _;

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("report.json");
    publish_workspace_file(&path, b"previous report").unwrap();
    let mut reader = std::fs::File::open(&path).unwrap();

    publish_workspace_file(&path, b"new report").unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"new report");
    let mut previous = Vec::new();
    reader.read_to_end(&mut previous).unwrap();
    assert_eq!(previous, b"previous report");
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
}

#[cfg(unix)]
#[test]
fn replacement_preserves_existing_access_mode() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("report.json");
    std::fs::write(&path, b"previous report").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();

    publish_workspace_file(&path, b"new report").unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"new report");
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o640
    );
}

#[test]
fn publication_failure_leaves_no_temporary_file() {
    let directory = tempfile::tempdir().unwrap();
    let target = directory.path().join("report.json");
    std::fs::create_dir(&target).unwrap();
    let sentinel = target.join("sentinel");
    std::fs::write(&sentinel, b"keep").unwrap();

    // The temporary file can be written but cannot replace a directory.
    assert!(publish_workspace_file(&target, b"report").is_err());
    assert_eq!(std::fs::read(&sentinel).unwrap(), b"keep");
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);

    let missing = directory.path().join("missing/report.json");
    assert_eq!(
        publish_workspace_file(&missing, b"report")
            .unwrap_err()
            .kind(),
        io::ErrorKind::NotFound
    );
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
}

#[cfg(unix)]
#[test]
fn publication_does_not_replace_a_socket() {
    use std::os::unix::fs::FileTypeExt as _;
    use std::os::unix::net::UnixListener;

    let directory = tempfile::tempdir().unwrap();
    let target = directory.path().join("report.sock");
    let _listener = UnixListener::bind(&target).unwrap();
    assert_eq!(
        publish_workspace_file(&target, b"report")
            .unwrap_err()
            .kind(),
        io::ErrorKind::InvalidInput
    );
    assert!(
        std::fs::symlink_metadata(&target)
            .unwrap()
            .file_type()
            .is_socket()
    );
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
}
