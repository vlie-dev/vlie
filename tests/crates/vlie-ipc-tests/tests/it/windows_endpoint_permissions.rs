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

    let change = |arguments: &[&str]| {
        let changed = std::process::Command::new("icacls")
            .arg(address.run_dir())
            .args(arguments)
            .output()
            .unwrap();
        assert!(changed.status.success(), "{changed:?}");
    };
    // By SID, because account names are translated: the administrators may have access, and an
    // entry that denies the guests theirs grants nobody any.
    change(&["/grant", "*S-1-5-32-544:(OI)(CI)F"]);
    change(&["/deny", "*S-1-5-32-546:(W)"]);
    address.create_run_dir().unwrap();
    // Everyone may not.
    change(&["/grant", "*S-1-1-0:(OI)(CI)M"]);
    let error = address.create_run_dir().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::PermissionDenied);
}

#[test]
fn a_file_in_place_of_the_run_directory_is_refused() {
    let parent = tempfile::tempdir().unwrap();
    let address = Endpoint::in_directory("file", parent.path()).unwrap();
    std::fs::write(address.run_dir(), "kept").unwrap();
    let error = address.create_run_dir().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::PermissionDenied);
    assert_eq!(std::fs::read(address.run_dir()).unwrap(), b"kept");
}
