// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Per-folder sync generations, cancellations and first-sync offers.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_vfs::Vfs;

/// The syncs in flight, one per folder.
#[derive(Debug, Default)]
pub struct Syncs {
    /// Each folder's latest sync, keyed by canonical root, with its
    /// generation and running cancellation flag until it ends.
    running: FxHashMap<PathBuf, (u64, Option<Arc<AtomicBool>>)>,
    next: u64,
    /// Whether a sync that ended since the last reload succeeded.
    succeeded: bool,
    /// Folders that joined the session never synced, waiting for the
    /// editor's settings.
    unsynced: Vec<PathBuf>,
    /// Folders offered their first sync, keyed by canonical root, each once a
    /// session.
    offered: FxHashSet<PathBuf>,
}

/// What a sync's end asks of the server.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Ended {
    /// A later sync of the same folder runs, and its end decides.
    Superseded,
    /// Another folder's sync still runs.
    Waiting,
    /// Every sync ended and one succeeded, so the model changed.
    Reload,
    /// Every sync ended and each failed, so the model is as it was.
    Unchanged,
}

impl Syncs {
    /// Whether a sync runs, whose end indexes the workspace again.
    pub fn in_flight(&self) -> bool {
        !self.running.is_empty()
    }

    /// Whether this folder has a running sync.
    pub fn is_running(&self, root: &Path) -> bool {
        self.running.contains_key(&Vfs::canonical_path(root))
    }

    /// Start a sync of `root`, superseding and cancelling the one in flight
    /// there, and return its generation.
    pub fn start(&mut self, root: &Path) -> u64 {
        self.next += 1;
        let key = Vfs::canonical_path(root);
        if let Some((_, Some(cancel))) = self.running.insert(key, (self.next, None)) {
            cancel.store(true, Ordering::Release);
        }
        self.next
    }

    /// Attach `cancel` to the running sync `generation` of `root`. Returns
    /// `false` when the generation was already superseded or removed.
    pub fn attach_cancel(&mut self, root: &Path, generation: u64, cancel: Arc<AtomicBool>) -> bool {
        let key = Vfs::canonical_path(root);
        match self.running.get_mut(&key) {
            Some((current, slot)) if *current == generation => {
                *slot = Some(cancel);
                true
            }
            _ => false,
        }
    }

    /// Cancel and drop any in-flight sync for a removed folder.
    pub fn remove(&mut self, root: &Path) {
        let key = Vfs::canonical_path(root);
        if let Some((_, Some(cancel))) = self.running.remove(&key) {
            cancel.store(true, Ordering::Release);
        }
        if !self.in_flight() {
            // The workspace folder change already reloads the published model.
            self.succeeded = false;
        }
    }

    /// Hold the folders among `roots`, which just joined the session, that
    /// were never synced, until [`Self::take_first_syncs`] offers each its sync.
    pub fn queue_first_syncs(&mut self, roots: impl IntoIterator<Item = PathBuf>) {
        let unsynced = roots
            .into_iter()
            .filter(|root| vlie_sync_dispatch::needs_first_sync(root));
        self.unsynced.extend(unsynced);
    }

    /// The sync `generation` of `root` ended, successfully when `ok`.
    pub fn end(&mut self, root: &Path, generation: u64, ok: bool) -> Ended {
        let key = Vfs::canonical_path(root);
        if self.running.get(&key).map(|(current, _)| *current) != Some(generation) {
            return Ended::Superseded;
        }
        self.running.remove(&key);
        self.succeeded |= ok;
        if !self.running.is_empty() {
            return Ended::Waiting;
        }
        if std::mem::take(&mut self.succeeded) {
            Ended::Reload
        } else {
            Ended::Unchanged
        }
    }
    /// Number of canonical folders already offered their initial sync.
    pub fn first_offer_count(&self) -> usize {
        self.offered.len()
    }

    /// Take the queued first-sync offers still valid for the open folders.
    pub fn take_first_syncs(&mut self, roots: &[PathBuf]) -> Vec<PathBuf> {
        std::mem::take(&mut self.unsynced)
            .into_iter()
            .filter(|root| {
                let key = Vfs::canonical_path(root);
                roots.contains(root)
                    && !self.running.contains_key(&key)
                    && vlie_sync_dispatch::needs_first_sync(root)
                    && self.offered.insert(key)
            })
            .collect()
    }
}

/// What grants the folder at `root` trust (REQ-0757). A client that declares
/// the folder untrusted overrides the trust list, so only the editor can
/// grant it then.
pub fn trust_remedy(policy: vlie_sync_dispatch::TrustPolicy, root: &Path) -> String {
    match policy {
        vlie_sync_dispatch::TrustPolicy::ClientUntrusted => {
            "trust the folder in your editor, then sync again".to_owned()
        }
        vlie_sync_dispatch::TrustPolicy::ClientTrusted
        | vlie_sync_dispatch::TrustPolicy::UserList => vlie_sync_dispatch::trust_grant_remedy(root),
    }
}

/// Build the refusal text on disk, including the selected build tool.
pub fn refusal_message(policy: vlie_sync_dispatch::TrustPolicy, root: &Path) -> String {
    let refusal = vlie_sync_dispatch::untrusted_refusal(root);
    let remedy = trust_remedy(policy, root);
    format!(
        "project sync of {} refused: {refusal}; {remedy}",
        root.display()
    )
}

