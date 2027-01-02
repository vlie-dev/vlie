// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

#![cfg(unix)]

use vlie_test_support as _;

use std::fs::{File, TryLockError};
use vlie_core::OwnedFileLock;

#[test]
fn file_lock_releases_shared_open_file_description() {
    let temp = tempfile::NamedTempFile::new().unwrap();
    let open = || {
        File::options()
            .read(true)
            .write(true)
            .open(temp.path())
            .unwrap()
    };
    for acquire in [OwnedFileLock::lock, OwnedFileLock::lock_shared] {
        let file = open();
        // A duplicated descriptor shares the same open file description, as
        // a child between fork and exec does.
        let inherited = file.try_clone().unwrap();
        let guard = acquire(file).unwrap();
        let contender = open();
        assert!(matches!(
            contender.try_lock(),
            Err(TryLockError::WouldBlock)
        ));
        drop(guard);
        contender.try_lock().unwrap();
        contender.unlock().unwrap();
        drop(inherited);
    }
}
