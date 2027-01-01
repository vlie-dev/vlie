// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io;
use std::time::Duration;
use vlie_workspace_writes::write::fs_ops::{ERROR_SHARING_VIOLATION, retry_on_sharing_violation};

#[test]
fn sharing_violation_retries_until_success() {
    let mut attempts = 0;
    let result = retry_on_sharing_violation(
        || {
            attempts += 1;
            if attempts < 3 {
                Err(io::Error::from_raw_os_error(ERROR_SHARING_VIOLATION))
            } else {
                Ok(())
            }
        },
        Duration::from_millis(200),
        Duration::from_millis(5),
    );
    assert!(result.is_ok());
    assert_eq!(attempts, 3);
}

#[test]
fn sharing_violation_stops_after_timeout() {
    let mut attempts = 0;
    let result = retry_on_sharing_violation(
        || {
            attempts += 1;
            Err(io::Error::from_raw_os_error(ERROR_SHARING_VIOLATION))
        },
        Duration::from_millis(30),
        Duration::from_millis(5),
    );
    let err = result.unwrap_err();
    assert_eq!(err.raw_os_error(), Some(ERROR_SHARING_VIOLATION));
    assert!(attempts >= 2, "expected retries, got {attempts}");
}

#[test]
fn non_sharing_error_returns_immediately() {
    let mut attempts = 0;
    let result = retry_on_sharing_violation(
        || {
            attempts += 1;
            Err(io::Error::new(io::ErrorKind::PermissionDenied, "denied"))
        },
        Duration::from_millis(200),
        Duration::from_millis(5),
    );
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
    assert_eq!(attempts, 1);
}
