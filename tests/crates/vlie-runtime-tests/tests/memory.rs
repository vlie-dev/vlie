// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a process knows of its memory, and how it gives some back. Both are
//! the whole process's, so these tests have one of their own.

use vlie_test_support as _;

use std::sync::atomic::{AtomicUsize, Ordering};

use vlie_runtime::memory::*;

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

/// Memory that the process wrote is its own and resident, until it is freed.
/// The peak is what it was at most.
#[cfg(target_os = "linux")]
#[test]
fn written_memory_is_private_until_it_is_freed() {
    const SIZE: u64 = 96 << 20;
    const MOST: u64 = SIZE / 4 * 3;
    let figures = || (current_rss().unwrap(), private_rss().unwrap());
    let before = figures();
    assert!(before.1 <= before.0);
    let block = std::hint::black_box(vec![1_u8; SIZE as usize]);
    let during = figures();
    assert!(during.0 - before.0 > MOST, "{before:?} {during:?}");
    assert!(during.1 - before.1 > MOST, "{before:?} {during:?}");
    drop(block);
    let after = figures();
    assert!(during.0 - after.0 > MOST, "{during:?} {after:?}");
    assert!(during.1 - after.1 > MOST, "{during:?} {after:?}");
    // The kernel counts the pages of each thread apart and adds them up now
    // and then, so the two figures are some pages apart.
    assert!(peak_rss().unwrap() + (8 << 20) > during.0);
}

/// Bytes, not pages or kibibytes: what this process holds lies between 64 KiB
/// and the memory of the machine.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn every_figure_is_in_bytes() {
    let machine = physical_memory().unwrap();
    for figure in [current_rss(), private_rss(), peak_rss()] {
        let figure = figure.unwrap();
        assert!((1 << 16..machine).contains(&figure), "{figure} {machine}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn the_machine_has_the_memory_that_the_kernel_reports() {
    // SAFETY: `sysinfo` holds only integers, so all zeros is a value of it,
    // and the call writes one there.
    let info = unsafe {
        let mut info: libc::sysinfo = std::mem::zeroed();
        assert_eq!(libc::sysinfo(&raw mut info), 0);
        info
    };
    let total = info.totalram * u64::from(info.mem_unit);
    assert_eq!(physical_memory(), Some(total));
}

/// A process without the right to ask, or without `/proc`, has no figure. It
/// has none of zero.
#[cfg(target_os = "linux")]
#[test]
fn a_figure_that_the_system_withholds_is_none() {
    use vlie_runtime_tests::faults::{Fault, failing};

    let withheld = [
        Fault::new(libc::SYS_openat, libc::ENOENT),
        Fault::new(libc::SYS_getrusage, libc::EPERM),
    ];
    let figures = failing(&withheld, || [current_rss(), private_rss(), peak_rss()]);
    assert_eq!(figures, [None; 3]);
}

/// The engine registers the purge of its allocator when it starts. Before
/// that, and in a process that has none, there is nothing to do.
#[test]
fn the_first_registered_purge_is_the_one_that_runs() {
    static FIRST: AtomicUsize = AtomicUsize::new(0);
    static SECOND: AtomicUsize = AtomicUsize::new(0);
    let counts = || {
        (
            FIRST.load(Ordering::Relaxed),
            SECOND.load(Ordering::Relaxed),
        )
    };
    purge();
    set_purge(|| {
        FIRST.fetch_add(1, Ordering::Relaxed);
    });
    assert_eq!(counts(), (0, 0), "registered, not run");
    set_purge(|| {
        SECOND.fetch_add(1, Ordering::Relaxed);
    });
    purge();
    purge();
    assert_eq!(counts(), (2, 0));
}
