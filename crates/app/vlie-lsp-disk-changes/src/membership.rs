// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Applying an off-writer discovery to live membership and usage indexes.

use super::Membership;
use std::path::PathBuf;
use vlie_lsp_usage_collection::Collector;
use vlie_salsa::{Db as _, VlieDatabase};
use vlie_vfs::Vfs;
use vlie_workspace::{Discovery, SourceLayout};

/// A discovery of the folders, made off the main loop under watch
/// generation `generation`.
pub struct Discovered {
    /// The watch generation the walk began in.
    pub generation: u64,
    /// What the folders hold.
    pub discovery: Discovery,
}

/// Outcome of applying an off-writer membership discovery to the database.
pub struct DiscoveredOutcome {
    /// The files and directories the discovery could not read.
    pub unread: Vec<PathBuf>,
    /// Whether membership, its order or the record of copies changed.
    pub changed: bool,
    /// Whether results that read the list of files are stale.
    pub notify_files_changed: bool,
}

/// A discovery that reconciled the database, before the owning session
/// records its mutation and installs the new layout and store membership.
pub struct ReconciledDiscovery {
    summary: vlie_workspace::ChangeSummary,
    discovery: Discovery,
    changed: bool,
    notify_files_changed: bool,
}

impl ReconciledDiscovery {
    /// Whether workspace membership, order or copy metadata changed.
    pub fn changed(&self) -> bool {
        self.changed
    }

    /// Install the layout and retire or track files in the usage stores
    /// after the session has recorded the database write.
    pub fn finish(
        mut self,
        membership: &mut Membership,
        db: &VlieDatabase,
        vfs: &Vfs,
        layout: &mut SourceLayout,
        usages: &mut Collector,
    ) -> DiscoveredOutcome {
        *layout = self.discovery.into_layout();
        membership.arrived = std::mem::take(&mut self.summary.arrived);
        usages.retire(db, vfs, &self.summary);
        for &file in &self.summary.added {
            usages.track(vfs, file);
        }
        DiscoveredOutcome {
            unread: self.summary.unread,
            changed: self.changed,
            notify_files_changed: self.notify_files_changed,
        }
    }
}

/// Place or retire members for a discovery of the current watch generation.
/// Stale generations never take the pending arrivals.
pub fn reconcile(
    membership: &mut Membership,
    db: &mut VlieDatabase,
    vfs: &mut Vfs,
    watch_generation: u64,
    Discovered {
        generation,
        discovery,
    }: Discovered,
) -> Option<ReconciledDiscovery> {
    if generation != watch_generation {
        return None;
    }
    membership.discovery_pending = false;
    let arrived = std::mem::take(&mut membership.arrived);
    let copy_keepers_before = db.workspace().map(|w| w.copy_keepers(db).clone());
    let summary = vlie_workspace::reconcile_membership(db, vfs, &discovery, &arrived);
    let copy_keepers_changed = db
        .workspace()
        .is_some_and(|w| copy_keepers_before.as_ref() != Some(w.copy_keepers(db)));
    let notify_files_changed = summary.changed_membership() || !summary.rejected.is_empty();
    let changed = notify_files_changed || copy_keepers_changed;
    Some(ReconciledDiscovery {
        summary,
        discovery,
        changed,
        notify_files_changed,
    })
}
