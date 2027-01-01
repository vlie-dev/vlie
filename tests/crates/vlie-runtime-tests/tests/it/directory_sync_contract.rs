// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io;
use vlie_runtime::fs::directory_sync_unsupported;

#[test]
fn atomic_directory_sync_only_ignores_unsupported_errors() {
    assert!(directory_sync_unsupported(&io::Error::from_raw_os_error(
        libc::EINVAL
    )));
    assert!(directory_sync_unsupported(&io::Error::from_raw_os_error(
        libc::ENOTSUP
    )));
    assert!(!directory_sync_unsupported(&io::Error::from_raw_os_error(
        libc::EIO
    )));
    assert!(!directory_sync_unsupported(&io::Error::from_raw_os_error(
        libc::EACCES
    )));
}
