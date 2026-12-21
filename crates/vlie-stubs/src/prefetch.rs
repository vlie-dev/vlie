// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Warming archive indexes ahead of the analysis that will demand them.
//!
//! Decoding the classpath is demand-driven, which is the right *semantic* model:
//! opening one file in an editor should not index ninety jars. But it turns a
//! predictable startup cost into unpredictable mid-analysis latency, and under a
//! pool it produces a thundering herd — every worker discovers it needs
//! `java.base` at the same moment.
//!
//! Prefetching is an optimization layered on that model, never a replacement for
//! it. **Correctness never depends on the prefetch**; it only decides whether a
//! later lookup blocks. If it has not reached an archive, the demand path builds
//! it, and if it is midway through one, the demand path waits on the same
//! `OnceLock` slot rather than starting a second build — which is exactly what
//! [`crate::queries`]'s single-flight memo is for. Without single-flight, a
//! prefetch would *cause* the duplicate work it is meant to avoid.
//!
//! The pool is small and separate from the analysis pool on purpose. This work
//! blocks on disk; spending CPU-pool slots on threads waiting for I/O takes
//! those slots away from analysis, and blocking inside a work-stealing worker is
//! a classic way to deadlock.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Upper bound on prefetch threads, whatever the analysis pool is sized to.
///
/// This work is I/O-bound, so more threads than the storage will service
/// concurrently buys nothing and costs memory: each one can hold a decompressed
/// archive index mid-build.
const MAX_PREFETCH_THREADS: usize = 4;

/// A prefetch running in the background.
///
/// Dropping it detaches — the work continues and the results stay in the memo,
/// because a prefetch has no result the caller needs. [`Prefetch::join`] is for
/// callers that want the classpath warm before they proceed.
pub struct Prefetch {
    handles: Vec<std::thread::JoinHandle<()>>,
}

impl Prefetch {
    /// Wait for the prefetch to finish.
    pub fn join(self) {
        for handle in self.handles {
            let _ = handle.join();
        }
    }
}

/// Start indexing `archives` in the background, in the order given.
///
/// Order is the priority: callers put the archives every file needs — the JDK
/// image, the Kotlin stdlib — first, since a test-scope jar may never be touched
/// at all. Workers claim from a shared cursor rather than taking a fixed slice
/// each, so the front of the list is genuinely worked first instead of being
/// spread across threads that also hold the tail.
///
/// `analysis_jobs` caps the pool alongside `MAX_PREFETCH_THREADS`, so a run
/// pinned to `--jobs 1` does not quietly get four more threads.
pub fn prefetch_archives(archives: Vec<vlie_salsa::JarEntry>, analysis_jobs: usize) -> Prefetch {
    let threads = analysis_jobs
        .min(MAX_PREFETCH_THREADS)
        .min(archives.len())
        .max(1);
    if archives.is_empty() {
        return Prefetch {
            handles: Vec::new(),
        };
    }

    let archives = Arc::new(archives);
    let cursor = Arc::new(AtomicUsize::new(0));
    let handles = (0..threads)
        .filter_map(|i| {
            let archives = Arc::clone(&archives);
            let cursor = Arc::clone(&cursor);
            std::thread::Builder::new()
                .name(format!("vlie-prefetch-{i}"))
                .spawn(move || {
                    loop {
                        let index = cursor.fetch_add(1, Ordering::Relaxed);
                        let Some(archive) = archives.get(index) else {
                            break;
                        };
                        // The result is discarded: the point is the memo it
                        // leaves behind, which the demand path will find.
                        let _ = crate::queries::warm_archive_index(
                            &archive.path,
                            archive.hash,
                            archive.release,
                        );
                    }
                })
                // A prefetch thread that will not spawn is not worth failing
                // over; the demand path still works.
                .ok()
        })
        .collect();

    Prefetch { handles }
}
