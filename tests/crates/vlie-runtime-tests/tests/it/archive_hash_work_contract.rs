// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::FileStamp;
use vlie_runtime::archive_hash::*;

#[test]
fn settled_archive_digest_is_shared_by_the_scan_and_open_readers() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settled.jar");
    std::fs::write(&path, b"a settled archive").unwrap();
    std::thread::sleep(FileStamp::SETTLE + std::time::Duration::from_millis(100));
    ARCHIVE_HASH_READS.set(0);
    let scanned = hash_classpath_entry_cached(&path).unwrap();
    let mut open = std::fs::File::open(&path).unwrap();
    assert_eq!(hash_open_archive_cached(&mut open).unwrap(), scanned);
    assert_eq!(hash_classpath_entry_cached(&path).unwrap(), scanned);
    assert_eq!(ARCHIVE_HASH_READS.get(), 1);
}
