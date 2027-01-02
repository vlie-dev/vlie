// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What [`Collector`]'s file membership tables cost once a burst of tracked
//! files is retired.
//!
//! An executable has one allocator, so this file is its own binary.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::path::Path;
use std::sync::Arc;

use vlie_core::FileId;
use vlie_lsp_usage_collection::{Collector, UsageStore};
use vlie_salsa::VlieDatabase;
use vlie_test_mocks::usages::MockUsageStore;
use vlie_test_support as _;
use vlie_vfs::{FileLanguage, Vfs};
use vlie_workspace::ChangeSummary;

thread_local! {
    /// Bytes allocated and freed on this thread.
    static BYTES: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
}

struct Counting;

fn count(allocated: usize, freed: usize) {
    let _ = BYTES.try_with(|bytes| {
        let (before, gone) = bytes.get();
        bytes.set((before + allocated, gone + freed));
    });
}

// SAFETY: delegates directly to the system allocator and updates a thread-local
// counter without allocating or unwinding.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size(), 0);
        // SAFETY: caller upholds `GlobalAlloc::alloc`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        count(0, layout.size());
        // SAFETY: caller upholds `GlobalAlloc::dealloc`.
        unsafe { System.dealloc(at, layout) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

const BURST: usize = 8_192;

fn live() -> usize {
    let (allocated, freed) = BYTES.get();
    allocated - freed
}

/// Retiring a burst of tracked files from [`Collector`] gives back the
/// B-tree memory of the retired entries so only surviving members stay live.
#[test]
fn collector_membership_reclaims_memory_after_deletion_burst() {
    let root = Path::new("/virtual/alloc/app");
    let store = MockUsageStore::new(root);
    let mut vfs = Vfs::new();
    let files: Vec<FileId> = (0..BURST)
        .map(|i| vfs.intern_file(root.join(format!("F{i}.java")), FileLanguage::Java))
        .collect();
    let db = VlieDatabase::new();
    let mut collector = Collector::default();
    collector.add_usage_store(root, Arc::clone(&store) as Arc<dyn UsageStore>, Vec::new());

    let before = live();
    for &file in &files {
        collector.track(&vfs, file);
    }
    let peak = live().saturating_sub(before);
    assert!(
        peak > 128 * 1024,
        "expected burst membership peak > 128 KiB, got {peak} bytes"
    );

    let (survivors, retired) = files.split_at(8);
    assert_eq!(survivors.len(), 8);
    collector.retire(
        &db,
        &vfs,
        &ChangeSummary {
            removed: retired.to_vec(),
            ..ChangeSummary::default()
        },
    );
    let left = live().saturating_sub(before);
    assert!(
        left < 16 * 1024,
        "expected retired membership to reclaim below 16 KiB, left {left} bytes of {peak}"
    );
}
