// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The disk as a finite command found it, applied in the writer's turn.

use std::path::PathBuf;

use vlie_vfs::{FileDurability, RawFileEvent};
use vlie_workspace::Discovery;

use super::{Discovered, apply_changes, apply_discovered};
use crate::server::ServerState;

/// Apply a finite command's off-thread discovery after verifying its revision.
pub(crate) fn refresh_for_command(
    state: &mut ServerState,
    events: &[RawFileEvent],
    discovery: Option<Discovery>,
) -> Vec<PathBuf> {
    state
        .workspace
        .membership
        .rescans
        .settle(events.iter().map(|event| event.path.as_path()));
    let mut validated = state
        .workspace
        .vfs
        .validate_disk_events(events, |_| FileDurability::Medium);
    let mut unread = std::mem::take(&mut validated.unread);
    let summary = apply_changes(state, validated);
    let mut discovery_changed = false;
    let mut discovery_files_changed = false;
    if let Some(discovery) = discovery {
        if let Some(summary) = &summary {
            state
                .workspace
                .membership
                .arrived
                .extend(summary.arrived.iter().copied());
        }
        let generation = state.workspace.watch.generation();
        let outcome = apply_discovered(
            state,
            Discovered {
                generation,
                discovery,
            },
        );
        unread.extend(outcome.unread);
        discovery_changed = outcome.changed;
        discovery_files_changed = outcome.notify_files_changed;
    }
    if summary.is_some() || discovery_changed {
        state.refresh_published_sibling_bases();
    }
    if summary.is_some() || discovery_files_changed {
        crate::delivery::files_changed(state);
    }
    unread
}
