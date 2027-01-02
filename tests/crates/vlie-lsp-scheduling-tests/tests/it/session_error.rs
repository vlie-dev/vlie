// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::error::Error as _;
use std::io::{Error, ErrorKind};

use vlie_lsp_scheduling::session_error::SessionError;

fn disk() -> SessionError {
    SessionError::Disk {
        path: "/w/A.java".into(),
        error: Error::from(ErrorKind::NotFound),
    }
}

/// A command that shares an editor's workspace asks again when the
/// workspace only moved on, reads the folder itself when it can't share
/// the workspace, and reports every other outcome. No error calls for both.
#[test]
fn each_refusal_calls_for_a_retry_a_fallback_or_a_report() {
    #[derive(Debug, PartialEq)]
    enum Next {
        Retry,
        Fallback,
        Report,
    }
    for (error, next) in [
        (SessionError::Refreshing, Next::Retry),
        (SessionError::RevisionChanged, Next::Retry),
        (SessionError::Closed, Next::Fallback),
        (SessionError::Unavailable, Next::Fallback),
        (SessionError::Configuration, Next::Fallback),
        (SessionError::OtherFolders, Next::Fallback),
        (SessionError::Cancelled, Next::Report),
        (SessionError::Busy, Next::Report),
        (SessionError::Failed, Next::Report),
        (disk(), Next::Report),
    ] {
        let called_for = match (error.can_retry(), error.can_fallback()) {
            (true, false) => Next::Retry,
            (false, true) => Next::Fallback,
            (false, false) => Next::Report,
            (true, true) => panic!("{error:?} calls for both"),
        };
        assert_eq!(called_for, next, "{error:?}");
    }
}

/// An unreadable file's report names the file and keeps the cause.
#[test]
fn a_disk_failure_names_its_file_and_cause() {
    let error = disk();
    assert!(error.to_string().contains("/w/A.java"), "{error}");
    let cause = error.source().and_then(|cause| cause.downcast_ref());
    assert_eq!(cause.map(Error::kind), Some(ErrorKind::NotFound));
}

#[test]
fn every_non_disk_variant_formats_exact_display_message_and_has_no_error_source() {
    let cases = [
        (
            SessionError::Closed,
            false,
            true,
            "the editor workspace closed",
        ),
        (
            SessionError::Cancelled,
            false,
            false,
            "the workspace call was cancelled",
        ),
        (
            SessionError::Unavailable,
            false,
            true,
            "the editor workspace has no complete semantic index",
        ),
        (
            SessionError::Configuration,
            false,
            true,
            "the command configuration or trust differs from the editor workspace",
        ),
        (
            SessionError::OtherFolders,
            false,
            true,
            "the editor workspace has other folders besides the command's",
        ),
        (
            SessionError::RevisionChanged,
            true,
            false,
            "the analysis revision changed during the command",
        ),
        (
            SessionError::Busy,
            false,
            false,
            "the workspace writer is waiting for active snapshots",
        ),
        (
            SessionError::Refreshing,
            true,
            false,
            "the workspace index is being refreshed",
        ),
        (
            SessionError::Failed,
            false,
            false,
            "the workspace call failed internally",
        ),
    ];

    for (variant, expected_retry, expected_fallback, expected_message) in cases {
        assert_eq!(variant.can_retry(), expected_retry, "{variant:?}");
        assert_eq!(variant.can_fallback(), expected_fallback, "{variant:?}");
        assert_eq!(variant.to_string(), expected_message, "{variant:?}");
        assert!(
            variant.source().is_none(),
            "{variant:?} must have no source"
        );
        assert!(!format!("{variant:?}").is_empty());
    }
}

#[test]
fn disk_variant_preserves_custom_io_error_source_kind_message_and_path_formatting() {
    let kinds = [
        (ErrorKind::PermissionDenied, "read denied on mount"),
        (ErrorKind::InvalidData, "invalid utf-8 stream"),
        (ErrorKind::TimedOut, "network volume timed out"),
    ];

    for (kind, detail) in kinds {
        let path = std::path::PathBuf::from("/workspace/my module/src/Main.kt");
        let io_err = Error::new(kind, detail);
        let expected_io_text = io_err.to_string();
        let err = SessionError::Disk {
            path: path.clone(),
            error: io_err,
        };

        assert!(!err.can_retry());
        assert!(!err.can_fallback());
        assert_eq!(
            err.to_string(),
            format!("could not read {}: {expected_io_text}", path.display())
        );

        let source = err.source().expect("Disk error carries io::Error source");
        assert_eq!(source.to_string(), expected_io_text);
        let downcast = source
            .downcast_ref::<Error>()
            .expect("source downcasts to std::io::Error");
        assert_eq!(downcast.kind(), kind);
    }
}
