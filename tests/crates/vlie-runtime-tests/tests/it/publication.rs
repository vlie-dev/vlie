// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use vlie_runtime::filesystem::publish_workspace_file;
use vlie_runtime_tests::{is_child, run_again};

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

/// The report takes the place of a link. What the link led to belongs to
/// someone else.
#[cfg(unix)]
#[test]
fn a_link_is_replaced_and_its_target_kept() {
    let directory = tempfile::tempdir().unwrap();
    let target = directory.path().join("target");
    std::fs::write(&target, b"keep").unwrap();
    let link = directory.path().join("report.json");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    publish_workspace_file(&link, b"report").unwrap();
    assert!(link.symlink_metadata().unwrap().is_file());
    assert_eq!(std::fs::read(&link).unwrap(), b"report");
    assert_eq!(std::fs::read(&target).unwrap(), b"keep");
}

/// A user who may read a report alone keeps it so, and a new one gets what
/// the system gives a new file.
#[cfg(unix)]
#[test]
fn a_report_gets_the_mode_of_the_one_it_replaces_or_of_a_new_file() {
    let directory = tempfile::tempdir().unwrap();
    let mode = |name: &str| {
        let metadata = directory.path().join(name).metadata().unwrap();
        metadata.permissions().mode() & 0o777
    };
    std::fs::write(directory.path().join("plain"), b"").unwrap();
    publish_workspace_file(&directory.path().join("new"), b"report").unwrap();
    assert_eq!(mode("new"), mode("plain"));
    for bits in [0o600, 0o666, 0o200, 0o755] {
        let path = directory.path().join("report");
        std::fs::set_permissions(
            directory.path().join("plain"),
            std::fs::Permissions::from_mode(bits),
        )
        .unwrap();
        std::fs::rename(directory.path().join("plain"), &path).unwrap();
        publish_workspace_file(&path, b"report").unwrap();
        assert_eq!(mode("report"), bits, "{bits:o}");
        std::fs::write(directory.path().join("plain"), b"").unwrap();
    }
}

#[test]
fn a_path_that_names_no_file_is_refused() {
    for path in ["", "/", ".."] {
        let error = publish_workspace_file(Path::new(path), b"report").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{path:?}");
    }
}

#[test]
fn a_bare_file_name_is_published_in_the_working_directory() {
    if is_child() {
        for report in [&b"first"[..], b"second"] {
            publish_workspace_file(Path::new("report"), report).unwrap();
        }
        return;
    }
    let directory = tempfile::tempdir().unwrap();
    run_again(
        "publication::a_bare_file_name_is_published_in_the_working_directory",
        |command| {
            command.current_dir(directory.path());
        },
    );
    let report = std::fs::read(directory.path().join("report")).unwrap();
    assert_eq!(report, b"second");
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
}

/// The name of a temporary file of this process. The sequence starts at zero,
/// so a test that counts on a name runs in a process of its own.
fn temporary(sequence: u32) -> String {
    format!(".vlie-publish.{}.{sequence}.tmp", std::process::id())
}

/// The temporary file of a killed process with the same number is left alone.
#[test]
fn a_leftover_temporary_file_is_neither_used_nor_removed() {
    if !is_child() {
        run_again(
            "publication::a_leftover_temporary_file_is_neither_used_nor_removed",
            |_| {},
        );
        return;
    }
    let directory = tempfile::tempdir().unwrap();
    let left = [0, 1, 3].map(|sequence| directory.path().join(temporary(sequence)));
    for path in &left {
        std::fs::write(path, b"left").unwrap();
    }
    let path = directory.path().join("report");
    for report in [b"first", b"again"] {
        publish_workspace_file(&path, report).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), report);
    }
    for path in &left {
        assert_eq!(std::fs::read(path).unwrap(), b"left");
    }
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 4);
}

/// A report can have the name that its temporary file would get. A reader
/// still finds it whole or not at all.
#[test]
fn a_report_named_like_a_temporary_file_appears_whole() {
    if !is_child() {
        run_again(
            "publication::a_report_named_like_a_temporary_file_appears_whole",
            |_| {},
        );
        return;
    }
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join(temporary(0));
    let payload = vec![b'r'; 16 << 20];
    std::thread::scope(|scope| {
        let publisher = scope.spawn(|| publish_workspace_file(&path, &payload));
        loop {
            let finished = publisher.is_finished();
            if let Ok(metadata) = path.metadata() {
                assert_eq!(metadata.len(), payload.len() as u64);
            }
            if finished {
                break;
            }
        }
        publisher.join().unwrap().unwrap();
    });
    assert!(path.is_file());
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
}
