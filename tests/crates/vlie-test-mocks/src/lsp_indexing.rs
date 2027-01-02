// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared substitutes for `vlie-lsp-workspace-indexing` ports:
//! [`HeldSourceScanner`] for pausing source scans deterministically without a
//! release-compiled hold hook, and [`MockWorkspaceSharing`] for daemon sibling
//! lookup and publication assertions.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use parking_lot::{Condvar, Mutex};
use vlie_lsp_delivery::window::Progress;
use vlie_lsp_workspace_indexing::{DiskSourceScanner, Scanned, SourceScanner, WorkspaceSharing};
use vlie_vfs::DiskReader;
use vlie_workspace::{ContentInterner, InternerPartition, TenantId};
use vlie_workspace_git::SiblingBase;

#[derive(Default)]
struct HoldState {
    held: bool,
    released: bool,
}

/// [`SourceScanner`] substitute delegating to [`DiskSourceScanner`] and
/// pausing after the source read completes until [`HeldSourceScanner::release`]
/// is called.
#[derive(Default)]
pub struct HeldSourceScanner {
    gate: Arc<(Mutex<HoldState>, Condvar)>,
    scans: AtomicUsize,
}

impl HeldSourceScanner {
    /// Creates a scanner that pauses each scan until [`Self::release`].
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Block until a scanning worker reaches the post-read pause point.
    pub fn wait_until_held(&self) {
        let (lock, condvar) = &*self.gate;
        let mut state = lock.lock();
        while !state.held {
            condvar.wait(&mut state);
        }
    }

    /// Release all waiting and subsequent scans on this scanner.
    pub fn release(&self) {
        let (lock, condvar) = &*self.gate;
        let mut state = lock.lock();
        state.released = true;
        condvar.notify_all();
    }

    /// Number of [`SourceScanner::scan`] calls observed so far.
    pub fn scan_count(&self) -> usize {
        self.scans.load(Ordering::Acquire)
    }
}

impl SourceScanner for HeldSourceScanner {
    fn scan(
        &self,
        roots: Vec<PathBuf>,
        reader: &DiskReader,
        cache: &Path,
        sharing: Option<&WorkspaceSharing>,
        progress: Progress,
        started: Instant,
    ) -> Scanned {
        self.scans.fetch_add(1, Ordering::AcqRel);
        let result = DiskSourceScanner.scan(roots, reader, cache, sharing, progress, started);
        if matches!(result, Scanned::Done(_)) {
            let (lock, condvar) = &*self.gate;
            let mut state = lock.lock();
            state.held = true;
            condvar.notify_all();
            while !state.released {
                condvar.wait(&mut state);
            }
        }
        result
    }
}

/// A published sibling snapshot and the optional number of delta files read.
pub type SiblingPublication = Option<(Arc<SiblingBase>, Option<usize>)>;

/// Shared in-memory daemon substitute implementing [`WorkspaceSharing`]
/// callbacks while recording sibling lookups and publications.
pub struct MockWorkspaceSharing {
    /// Wiring struct passed into `scan_sources`, `attach_folder`, and
    /// `refresh_sibling_bases`.
    pub sharing: WorkspaceSharing,
    /// `(partition, canonical_folder)` pairs requested through `find_sibling`.
    pub asked: Arc<Mutex<Vec<(InternerPartition, PathBuf)>>>,
    /// `(canonical_folder, publication)` pairs recorded by `publish_sibling`.
    pub published: Arc<Mutex<Vec<(PathBuf, SiblingPublication)>>>,
}

impl MockWorkspaceSharing {
    /// Creates a mock daemon with no warm sibling snapshot.
    pub fn new() -> Self {
        Self::offering(None)
    }

    /// Creates a mock daemon offering `warm` to every folder except `warm`'s
    /// own root.
    pub fn offering(warm: Option<Arc<SiblingBase>>) -> Self {
        Self::answering(move |target| warm.clone().filter(|base| base.root() != target))
    }

    /// Creates a mock daemon answering sibling lookups via `answer`.
    pub fn answering(
        answer: impl Fn(&Path) -> Option<Arc<SiblingBase>> + Send + Sync + 'static,
    ) -> Self {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let published = Arc::new(Mutex::new(Vec::new()));
        let (log, publications) = (Arc::clone(&asked), Arc::clone(&published));
        Self {
            sharing: WorkspaceSharing {
                interner: Arc::new(ContentInterner::new()),
                tenant: TenantId::LOCAL,
                find_sibling: Arc::new(move |partition, target| {
                    log.lock().push((partition, target.to_path_buf()));
                    answer(target)
                }),
                publish_sibling: Arc::new(move |root, base| {
                    publications.lock().push((root.to_path_buf(), base));
                }),
            },
            asked,
            published,
        }
    }

    /// Drain all publications recorded since the last call.
    pub fn publications(&self) -> Vec<(PathBuf, SiblingPublication)> {
        std::mem::take(&mut self.published.lock())
    }
}

impl Default for MockWorkspaceSharing {
    fn default() -> Self {
        Self::new()
    }
}
