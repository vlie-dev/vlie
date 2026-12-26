// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How one connection belongs to the workspace it shares: the folders it
//! brings and takes away, and what the other connections hear of it.

use rustc_hash::FxHashSet;
use vlie_salsa::AvailabilityLevel;
use vlie_vfs::Vfs;

use super::{PeerChanged, RehomeWorkspace, ServerState, WorkspaceClient};
use crate::{delivery, uri};

impl ServerState {
    /// Attach connection-local state to the workspace during a writer turn.
    pub(crate) fn register_connection(&mut self) -> bool {
        let local = self
            .connection_roots
            .clone()
            .unwrap_or_else(|| self.roots.clone());
        self.workspace.clients.insert(
            self.connection_id,
            WorkspaceClient {
                client: self.client.clone(),
                roots: local.clone(),
            },
        );
        if self.workspace.leader.is_none() {
            self.workspace.leader = Some(self.connection_id);
        }
        let mut roots = self.workspace.roots.clone();
        let wanted = self
            .workspace
            .clients
            .values()
            .flat_map(|client| &client.roots)
            .map(|root| Vfs::canonical_path(root))
            .collect::<FxHashSet<_>>();
        roots.retain(|root| wanted.contains(&Vfs::canonical_path(root)));
        let mut additions: Vec<_> = self
            .workspace
            .clients
            .values()
            .flat_map(|client| client.roots.iter().cloned())
            .collect();
        additions.sort();
        // Keep the first client's folder order, including its configuration
        // precedence, and append folders introduced by later connections.
        for root in local.into_iter().chain(additions) {
            if !roots
                .iter()
                .any(|existing| Vfs::canonical_path(existing) == Vfs::canonical_path(&root))
            {
                roots.push(root);
            }
        }
        let changed = self.workspace.roots != roots;
        if changed && let Some(host) = &self.workspace.host {
            host.publish_roots(roots.iter().map(|root| Vfs::canonical_path(root)).collect());
        }
        self.workspace.roots = roots.clone();
        self.roots = roots;
        let reload = changed && self.workspace.started;
        if reload {
            self.reload();
        }
        reload
    }

    /// Keep connection-local document handles valid after a workspace reload.
    pub(crate) fn remap_open_documents(&mut self) {
        let mut renumbered = Vec::new();
        for (path, document) in &mut self.open {
            if let Some(file) = self.workspace.vfs.lookup(path)
                && file != document.file
            {
                renumbered.push((document.file, file));
                document.file = file;
            }
        }
        if !renumbered.is_empty() {
            delivery::renumber(self, &renumbered);
        }
    }

    /// Other editors receive refreshes for changes made during this turn.
    pub(crate) fn notify_peers(&self, before: AvailabilityLevel, mutations: u64) {
        let level = before != self.workspace.db.availability();
        if level || mutations != self.workspace.db_mutations {
            for (&id, client) in &self.workspace.clients {
                if id != self.connection_id {
                    let _ = client.client.emit(PeerChanged { level });
                }
            }
        }
    }

    /// Release only this editor's buffers; another editor may remain attached.
    pub(crate) fn disconnect_connection(&mut self) {
        let uris: Vec<_> = self.open.keys().map(|path| uri::from_path(path)).collect();
        for uri in uris {
            self.did_close(gen_lsp_types::DidCloseTextDocumentParams {
                text_document: gen_lsp_types::TextDocumentIdentifier { uri },
            });
        }
        self.workspace.clients.remove(&self.connection_id);
        if self.workspace.leader == Some(self.connection_id) {
            self.workspace.leader = self.workspace.clients.keys().copied().min();
            if let Some(leader) = self.workspace.leader
                && let Some(client) = self.workspace.clients.get(&leader)
            {
                if let Some(host) = &self.workspace.host {
                    host.bind_client(client.client.clone());
                }
                let _ = client.client.emit(RehomeWorkspace);
            }
        }
    }

    /// Publishes this connection's workspace folders to the session's records
    /// and to the daemon session map, which may refuse them. A shared
    /// workspace's `roots` also hold other editors' folders.
    pub(crate) fn publish_roots(&self) -> Result<(), crate::session::FoldersRefused> {
        let local = self.connection_roots.as_deref().unwrap_or(&self.roots);
        if let Some(endpoint) = &self.session_endpoint {
            endpoint.set_roots(local)?;
        }
        let canonical: Vec<_> = local.iter().map(|root| Vfs::canonical_path(root)).collect();
        crate::logging::report_workspaces(&canonical);
        Ok(())
    }
}
