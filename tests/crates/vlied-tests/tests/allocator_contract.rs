// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;

use vlied::allocator::*;

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc::new();
use std::alloc::{GlobalAlloc, Layout};

#[test]
fn allocation_statistics_are_opt_in_and_finite() {
    const CHILD: &str = "VLIE_TEST_ALLOC_REPORT";
    if std::env::var_os(CHILD).is_some() {
        report_stats();
        return;
    }
    for enabled in [false, true] {
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "allocation_statistics_are_opt_in_and_finite",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env_remove("VLIE_ALLOC_STATS");
        if enabled {
            command.env("VLIE_ALLOC_STATS", "1");
        }
        let output = command.output().unwrap();
        assert!(output.status.success(), "{output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(stderr.contains("Allocations:"), enabled, "{stderr}");
        assert!(!stderr.contains("NaN"), "{stderr}");
    }
}

#[cfg(all(feature = "alloc-stats", target_pointer_width = "64"))]
#[test]
fn failed_allocations_do_not_change_live_bytes() {
    const CHILD: &str = "VLIE_TEST_FAILED_ALLOC";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "failed_allocations_do_not_change_live_bytes",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        return;
    }
    let allocator = CountingAlloc::new();
    let small = Layout::from_size_align(32, 1).unwrap();
    let impossible = Layout::from_size_align(isize::MAX as usize, 1).unwrap();
    // SAFETY: layouts have nonzero sizes and valid alignment. The huge
    // requests cannot fit in a 64-bit process's virtual address space.
    // Any successful allocation is freed using its current layout.
    unsafe {
        use vlie_runtime::alloc_stats::{self, Phase};
        let before = alloc_stats::live_bytes();
        let calls = alloc_stats::allocations();
        let bytes = alloc_stats::allocated_bytes();
        let failed = alloc_stats::measure_allocs(Phase::TypeIntern, || allocator.alloc(impossible));
        let after = alloc_stats::live_bytes();
        assert_eq!(alloc_stats::allocations(), calls + 1);
        assert_eq!(
            alloc_stats::allocated_bytes(),
            bytes.wrapping_add(impossible.size() as u64)
        );
        if !failed.is_null() {
            allocator.dealloc(failed, impossible);
            panic!("the impossible allocation succeeded");
        }
        assert_eq!(after, before);
        let ptr = allocator.alloc(small);
        assert!(!ptr.is_null());
        ptr.write_bytes(0x5a, small.size());
        let before = alloc_stats::live_bytes();
        let calls = alloc_stats::allocations();
        let bytes = alloc_stats::allocated_bytes();
        let resized = alloc_stats::measure_allocs(Phase::TypeIntern, || {
            allocator.realloc(ptr, small, impossible.size())
        });
        let after = alloc_stats::live_bytes();
        assert_eq!(alloc_stats::allocations(), calls + 1);
        assert_eq!(
            alloc_stats::allocated_bytes(),
            bytes.wrapping_add(impossible.size() as u64)
        );
        if !resized.is_null() {
            allocator.dealloc(resized, impossible);
            panic!("the impossible reallocation succeeded");
        }
        assert_eq!(std::slice::from_raw_parts(ptr, small.size()), &[0x5a; 32]);
        allocator.dealloc(ptr, small);
        assert_eq!(after, before);
        let (_, span) = alloc_stats::spans()
            .into_iter()
            .find(|(name, _)| *name == "TypeIntern")
            .unwrap();
        assert_eq!(span.entries, 2);
        assert_eq!(span.allocations, 0);
        assert_eq!(span.retained, 0);
    }
}

#[test]
fn allocation_resize_preserves_alignment_and_contents() {
    let layout = Layout::from_size_align(32, 64).unwrap();
    let enlarged = Layout::from_size_align(128, 64).unwrap();
    let allocator = CountingAlloc::new();
    // SAFETY: both layouts have nonzero sizes and valid alignment.
    // Each pointer is checked before use and passed only to its own
    // allocator with its current layout.
    unsafe {
        let ptr = allocator.alloc_zeroed(layout);
        assert!(!ptr.is_null());
        assert!(ptr.addr().is_multiple_of(layout.align()));
        assert_eq!(std::slice::from_raw_parts(ptr, layout.size()), &[0; 32]);
        ptr.write_bytes(0x5a, layout.size());
        let resized = allocator.realloc(ptr, layout, enlarged.size());
        if resized.is_null() {
            allocator.dealloc(ptr, layout);
            panic!("the small resize failed");
        }
        assert!(resized.addr().is_multiple_of(enlarged.align()));
        assert_eq!(
            std::slice::from_raw_parts(resized, layout.size()),
            &[0x5a; 32]
        );
        let reduced = Layout::from_size_align(16, 64).unwrap();
        let shrunk = allocator.realloc(resized, enlarged, reduced.size());
        if shrunk.is_null() {
            allocator.dealloc(resized, enlarged);
            panic!("the small shrink failed");
        }
        assert!(shrunk.addr().is_multiple_of(reduced.align()));
        assert_eq!(
            std::slice::from_raw_parts(shrunk, reduced.size()),
            &[0x5a; 16]
        );
        allocator.dealloc(shrunk, reduced);
    }
}

#[test]
fn purge_on_each_worker_preserves_live_allocations() {
    std::thread::scope(|scope| {
        for value in 0..4u8 {
            scope.spawn(move || {
                let live = vec![value; 4096];
                drop(vec![value; 8192]);
                purge();
                assert!(live.iter().all(|byte| *byte == value));
            });
        }
    });
    purge();
}
