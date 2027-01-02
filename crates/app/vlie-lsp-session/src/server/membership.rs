// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How one connection belongs to the workspace it shares: the folders it
//! brings and takes away, and what the other connections hear of it.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use gen_lsp_types::InitializeParams;
use rustc_hash::{FxHashMap, FxHashSet};
use vlie_salsa::AvailabilityLevel;
use vlie_vfs::Vfs;

use super::{PeerChanged, RehomeWorkspace, ServerState, WorkspaceClient, WorkspaceData};
use crate::{delivery, uri};

impl ServerState {
    /// Attach connection-local state to the workspace during a writer turn.
    pub fn register_connection(&mut self) -> bool {
        if self.workspace.leader.is_some()
            && self.synced_clients_generation == Some(self.workspace.clients_generation)
            && let Some(existing) = self.workspace.clients.get(&self.connection_id)
            && existing.editor == self.editor_name
            && match &self.connection_roots {
                Some(local) => existing.roots == *local,
                None => existing.roots == self.roots,
            }
        {
            if self.roots != self.workspace.roots {
                self.roots.clone_from(&self.workspace.roots);
            }
            return false;
        }
        let local = self
            .connection_roots
            .clone()
            .unwrap_or_else(|| self.roots.clone());
        // A connection can join just after the previous owner disconnected,
        // before any surviving transport could receive a rehome event.
        let reattach = self.workspace.started && self.workspace.clients.is_empty();
        let client_changed = self
            .workspace
            .clients
            .get(&self.connection_id)
            .is_none_or(|existing| existing.roots != local || existing.editor != self.editor_name);
        self.workspace.clients.insert(
            self.connection_id,
            WorkspaceClient {
                client: self.client.clone(),
                roots: local.clone(),
                editor: self.editor_name.clone(),
            },
        );
        if client_changed {
            self.workspace.clients_generation += 1;
        }
        if self.workspace.leader.is_none() {
            self.workspace.leader = Some(self.connection_id);
        }
        let mut roots = self.workspace.roots.clone();
        let wanted = self.attached_roots();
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
        if changed {
            self.workspace.root_generation += 1;
            self.workspace.build_prompts.retain_roots(&roots);
            self.workspace.staleness.retain_roots(&roots);
            if let Some(host) = &self.workspace.host {
                host.publish_roots(roots.iter().map(|root| Vfs::canonical_path(root)).collect());
            }
        }
        self.workspace.roots = roots.clone();
        self.roots = roots;
        self.synced_clients_generation = Some(self.workspace.clients_generation);
        let reload = (changed || reattach) && self.workspace.started;
        if reattach {
            if let Some(host) = &self.workspace.host {
                host.bind_client(self.client.clone());
            }
            self.rehome_workspace();
        } else if reload {
            self.reload();
        }
        reload
    }

    /// The physical folder identities still attached by any editor.
    fn attached_roots(&self) -> FxHashSet<PathBuf> {
        self.workspace
            .clients
            .values()
            .flat_map(|client| &client.roots)
            .map(|root| Vfs::canonical_path(root))
            .collect()
    }

    /// Reinstall the workspace's background sources on its new leader.
    pub(super) fn rehome_workspace(&mut self) {
        crate::idle::start(self);
        self.reload();
    }

    /// Keep connection-local document handles valid after a workspace reload.
    pub fn remap_open_documents(&mut self) {
        let reloads = self.workspace.rebuilds.reloads();
        if self.synced_reloads == Some(reloads) {
            return;
        }
        self.synced_reloads = Some(reloads);
        if self.open.is_empty() {
            return;
        }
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
    pub fn notify_peers(&self, before: AvailabilityLevel, mutations: u64) {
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
    pub fn disconnect_connection(&mut self) {
        let uris: Vec<_> = self.open.keys().map(|path| uri::from_path(path)).collect();
        for uri in uris {
            self.did_close(gen_lsp_types::DidCloseTextDocumentParams {
                text_document: gen_lsp_types::TextDocumentIdentifier { uri },
            });
        }
        // The analysis this editor's documents held is free to go, also
        // when this quiet period has run all its actions.
        self.workspace.idle.active(Instant::now());
        if self.workspace.clients.remove(&self.connection_id).is_some() {
            self.workspace.clients_generation += 1;
        }
        self.synced_clients_generation = None;
        self.workspace.build_prompts.disconnect(self.connection_id);
        let wanted = self.attached_roots();
        let kept: Vec<_> = self
            .workspace
            .roots
            .iter()
            .filter(|root| wanted.contains(&Vfs::canonical_path(root)))
            .cloned()
            .collect();
        let roots_changed = kept.len() != self.workspace.roots.len();
        if roots_changed {
            self.workspace.build_prompts.retain_roots(&kept);
            self.workspace.staleness.retain_roots(&kept);
        }
        let watch_departed = self.workspace.watch.disconnected(self.connection_id);
        if watch_departed {
            self.workspace.build_prompts.pause();
        }
        if self.workspace.leader == Some(self.connection_id) || watch_departed {
            self.workspace.idle.stop_ticker();
            self.workspace.leader = self.workspace.clients.keys().copied().min();
            if let Some(leader) = self.workspace.leader
                && let Some(client) = self.workspace.clients.get(&leader)
            {
                if let Some(host) = &self.workspace.host {
                    host.bind_client(client.client.clone());
                }
                let _ = client.client.emit(RehomeWorkspace);
            }
        } else if roots_changed
            && let Some(leader) = self.workspace.leader
            && let Some(client) = self.workspace.clients.get(&leader)
        {
            let _ = client.client.emit(PeerChanged { level: false });
        }
    }

    /// Publishes this connection's workspace folders to the session's records
    /// and to the daemon session map, which may refuse them. A shared
    /// workspace's `roots` also hold other editors' folders.
    pub fn publish_roots(&self) -> Result<(), crate::session::FoldersRefused> {
        let local = self.connection_roots.as_deref().unwrap_or(&self.roots);
        if let Some(endpoint) = &self.session_endpoint {
            endpoint.set_roots(local)?;
        }
        let canonical: Vec<_> = local.iter().map(|root| Vfs::canonical_path(root)).collect();
        crate::logging::report_workspaces(&canonical);
        Ok(())
    }
}

impl WorkspaceData {
    /// How to name each attached connection to a user: its editor and the
    /// folders it has open.
    pub fn session_names(&self) -> FxHashMap<u64, String> {
        self.clients
            .iter()
            .map(|(&id, client)| {
                let mut name = format!("the language server session of {}", client.editor);
                for (i, root) in client.roots.iter().enumerate() {
                    name.push_str(if i == 0 { " on " } else { ", " });
                    name.push_str(&root.to_string_lossy());
                }
                (id, name)
            })
            .collect()
    }
}

/// The editor's own name and process, from `initialize`. The name reaches
/// terminals and logs, so it keeps no control characters.
pub fn editor_name(params: &InitializeParams) -> Arc<str> {
    let name: String = params
        .client_info
        .as_ref()
        .map_or("", |info| info.name.as_str())
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    let name = if name.is_empty() {
        "an editor"
    } else {
        name.as_str()
    };
    match params.process_id.filter(|id| *id > 0) {
        Some(process) => format!("{name} (process {process})").into(),
        None => name.into(),
    }
}
