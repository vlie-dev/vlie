// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Capture editor revisions from the workspace actor.

use crate::server::WorkspaceData;
use vlie_lsp_editor_state::versioned_edits::OpenBuffer;

impl WorkspaceData {
    /// Capture every attached connection's open buffers sorted by owner and path.
    pub fn commit_buffers(&self) -> Vec<OpenBuffer> {
        self.commit_buffers_named(&self.session_names())
    }

    pub(super) fn commit_buffers_named(
        &self,
        names: &rustc_hash::FxHashMap<u64, String>,
    ) -> Vec<OpenBuffer> {
        let mut buffers: Vec<_> = self
            .overlays
            .documents()
            .filter_map(|(owner, path, buffer)| {
                let client = self.clients.get(&owner)?;
                Some(OpenBuffer::capture(
                    owner,
                    path.to_path_buf(),
                    buffer,
                    names.get(&owner)?.clone(),
                    client.client.clone(),
                ))
            })
            .collect();
        buffers.sort_by(|a, b| (&a.owner, &a.path).cmp(&(&b.owner, &b.path)));
        buffers
    }
}
