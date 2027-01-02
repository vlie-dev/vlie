// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io;
use std::path::Path;

use vlie_runtime::filesystem::{open_read, publish_workspace_file};
#[cfg(unix)]
use vlie_runtime_tests::fifo;

use crate::{area, listed, until_won};

/// Publishes a report that takes a while to write as `report`, and calls
/// `meanwhile` when its temporary file has appeared beside it. Gives the
/// result of each, or `None` when the report was finished too early to see it.
fn publish_and<T>(report: &Path, meanwhile: impl FnOnce() -> T) -> Option<(io::Result<()>, T)> {
    let payload = vec![b'r'; 16 << 20];
    let directory = report.parent().unwrap();
    std::thread::scope(|scope| {
        let publisher = scope.spawn(|| publish_workspace_file(report, &payload));
        while listed(directory)
            .iter()
            .all(|name| !name.starts_with(".vlie-publish."))
        {
            if publisher.is_finished() {
                publisher.join().unwrap().unwrap();
                return None;
            }
        }
        let result = meanwhile();
        Some((publisher.join().unwrap(), result))
    })
}

/// A report belongs in the directory that was opened for it. Another that
/// takes its name meanwhile gets nothing. Windows can refuse to rename a
/// directory with an open file, and then no other can take its name.
#[test]
fn publication_stays_in_the_opened_parent_when_its_name_is_replaced() {
    until_won(|| {
        let area = area();
        let parent = area.workspace.path().join("sub");
        let moved = area.workspace.path().join("moved");
        std::fs::create_dir(&parent).unwrap();
        let Some((published, finished)) = publish_and(&parent.join("report"), || {
            let renamed = std::fs::rename(&parent, &moved);
            if cfg!(windows) && renamed.is_err() {
                return None;
            }
            renamed.unwrap();
            std::fs::create_dir(&parent).unwrap();
            Some(moved.join("report").exists())
        }) else {
            return false;
        };
        published.unwrap();
        let Some(finished) = finished else {
            return true;
        };
        assert_eq!(listed(&moved), ["report"]);
        assert!(listed(&parent).is_empty());
        !finished
    });
}

#[test]
fn confined_publication_replaces_a_file_a_reader_holds_open() {
    use std::io::Read as _;

    let area = area();
    let report = area.workspace.path().join("report");
    std::fs::write(&report, b"previous report").unwrap();
    let mut reader = open_read(&report).unwrap();

    publish_workspace_file(&report, b"new report").unwrap();
    assert_eq!(std::fs::read(&report).unwrap(), b"new report");
    let mut previous = Vec::new();
    reader.read_to_end(&mut previous).unwrap();
    assert_eq!(previous, b"previous report");
}

/// Checks that a publication refuses what `put` puts in the place of its
/// report, before it starts and while it writes, and leaves nothing behind.
#[cfg(unix)]
fn check_refused(kind: io::ErrorKind, put: impl Fn(&Path) -> io::Result<()>) {
    let first = area();
    let report = first.workspace.path().join("report");
    put(&report).unwrap();
    let error = publish_workspace_file(&report, b"report").unwrap_err();
    assert_eq!(error.kind(), kind);
    assert_eq!(listed(first.workspace.path()), ["report"]);

    until_won(|| {
        let area = area();
        let report = area.workspace.path().join("report");
        let Some((published, put)) = publish_and(&report, || put(&report)) else {
            return false;
        };
        // The report can be there already, and can replace what appears
        // between its last look and the rename.
        let (Ok(()), Err(error)) = (put, published) else {
            return false;
        };
        // No file replaces a directory, so the system refuses one that
        // appears in that moment.
        let refused = [kind, io::ErrorKind::IsADirectory];
        assert!(refused.contains(&error.kind()), "{error}");
        assert_eq!(listed(area.workspace.path()), ["report"]);
        true
    });
}

#[cfg(unix)]
#[test]
fn confined_publication_refuses_a_late_fifo_without_blocking() {
    check_refused(io::ErrorKind::InvalidInput, fifo);
}

#[cfg(unix)]
#[test]
fn confined_publication_refuses_a_linked_destination() {
    let temp = tempfile::tempdir().unwrap();
    let outside = temp.path().join("outside");
    std::fs::write(&outside, b"keep").unwrap();
    check_refused(io::ErrorKind::PermissionDenied, |report| {
        std::os::unix::fs::symlink(&outside, report)
    });
    assert_eq!(std::fs::read(&outside).unwrap(), b"keep");
}

#[cfg(unix)]
#[test]
fn confined_publication_refuses_a_directory() {
    check_refused(io::ErrorKind::InvalidInput, |report| {
        std::fs::create_dir(report)
    });
}

#[test]
fn confined_publication_creates_a_report_in_a_directory_that_is_there() {
    let area = area();
    let report = area.workspace.path().join("report");
    publish_workspace_file(&report, b"report").unwrap();
    assert_eq!(std::fs::read(&report).unwrap(), b"report");
    let missing = publish_workspace_file(&area.workspace.path().join("absent/report"), b"");
    assert_eq!(missing.unwrap_err().kind(), io::ErrorKind::NotFound);
    assert!(!area.workspace.path().join("absent").exists());
}
