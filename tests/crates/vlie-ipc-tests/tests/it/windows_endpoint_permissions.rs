// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

#![cfg(windows)]

use std::io::ErrorKind;
use vlie_ipc::Endpoint;

/// REQ-0770: the lock and the log lie in a directory no other user can write to, also when it
/// is made in a place whose permissions it would inherit.
#[test]
fn the_run_directory_is_private_and_one_open_to_others_is_refused() {
    let parent = tempfile::tempdir().unwrap();
    let address = Endpoint::in_directory("private", parent.path()).unwrap();
    address.create_run_dir().unwrap();
    // One that is there already passes too.
    address.create_run_dir().unwrap();
    assert!(address.lock_path().starts_with(address.run_dir()));

    // Everyone, by SID, because account names are translated.
    let opened = std::process::Command::new("icacls")
        .arg(address.run_dir())
        .args(["/grant", "*S-1-1-0:(OI)(CI)M"])
        .output()
        .unwrap();
    assert!(opened.status.success(), "{opened:?}");
    let error = address.create_run_dir().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::PermissionDenied);
}
