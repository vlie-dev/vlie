// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The disk as a finite command found it, applied in the writer's turn.

use std::path::PathBuf;

use vlie_vfs::{FileDurability, RawFileEvent};
use vlie_workspace::Discovery;

use super::{Discovered, apply_changes, discovered};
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
    if let Some(discovery) = discovery {
        if state.roots.len() == 1
            && let Some(layout) = discovery.layout()
        {
            state.workspace.layout = layout.clone();
        }
        if let Some(summary) = &summary {
            state
                .workspace
                .membership
                .arrived
                .extend(summary.arrived.iter().copied());
        }
        let generation = state.workspace.watch.generation();
        unread.extend(discovered(
            state,
            Discovered {
                generation,
                discovery,
            },
        ));
    }
    if summary.is_some() {
        state.refresh_published_sibling_bases();
        crate::delivery::files_changed(state);
    }
    unread
}
