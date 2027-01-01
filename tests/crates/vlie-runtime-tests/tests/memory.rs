// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

#![cfg(target_os = "linux")]

use vlie_test_support as _;

use vlie_runtime::memory::{current_rss, private_rss};

/// File-backed pages a process maps and reads count toward its resident
/// memory but not toward its private memory.
#[cfg(target_os = "linux")]
#[test]
fn mapped_file_pages_are_not_private() {
    use std::io::Write;
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(&vec![1u8; 64 << 20]).unwrap();
    let (Some(rss), Some(private)) = (current_rss(), private_rss()) else {
        return;
    };
    // SAFETY: the mapping is private to this test, read-only and
    // unmapped before the file closes.
    let total = unsafe {
        let length = 64 << 20;
        let map = libc::mmap(
            std::ptr::null_mut(),
            length,
            libc::PROT_READ,
            libc::MAP_SHARED,
            std::os::fd::AsRawFd::as_raw_fd(&file),
            0,
        );
        assert_ne!(map, libc::MAP_FAILED);
        let bytes = std::slice::from_raw_parts(map.cast::<u8>(), length);
        let total: u64 = bytes.iter().step_by(4096).map(|&b| u64::from(b)).sum();
        let grown = current_rss().unwrap() - rss;
        let private_grown = private_rss().unwrap().saturating_sub(private);
        libc::munmap(map, length);
        assert!(grown >= 48 << 20, "resident grew by {grown}");
        assert!(private_grown < 16 << 20, "private grew by {private_grown}");
        total
    };
    assert_eq!(total, 16384);
}
