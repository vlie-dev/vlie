// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How one connection belongs to the workspace it shares: the folders it
//! brings and takes away, and what the other connections hear of it.

use std::sync::Arc;

use gen_lsp_types::InitializeParams;
use rustc_hash::{FxHashMap, FxHashSet};
use vlie_salsa::AvailabilityLevel;
use vlie_vfs::Vfs;

use super::{PeerChanged, RehomeWorkspace, ServerState, WorkspaceClient, WorkspaceData};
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
                editor: self.editor_name.clone(),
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

impl WorkspaceData {
    /// How to name each attached connection to a user: its editor and the
    /// folders it has open.
    pub(crate) fn session_names(&self) -> FxHashMap<u64, String> {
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
pub(super) fn editor_name(params: &InitializeParams) -> Arc<str> {
    let value = serde_json::to_value(params).unwrap_or_default();
    let name: String = value["clientInfo"]["name"]
        .as_str()
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    let name = if name.is_empty() {
        "an editor"
    } else {
        name.as_str()
    };
    match value["processId"].as_u64() {
        Some(process) => format!("{name} (process {process})").into(),
        None => name.into(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::editor_name;

    fn name_of(params: serde_json::Value) -> String {
        editor_name(&serde_json::from_value(params).unwrap()).to_string()
    }

    /// `SPC-0755`: the description a refused write shows for a session.
    #[test]
    fn a_session_is_named_by_its_editor_and_process() {
        for (params, name) in [
            (
                json!({"processId": 42, "clientInfo": {"name": "Neovim"}}),
                "Neovim (process 42)",
            ),
            (
                json!({"processId": null, "clientInfo": {"name": "Neo\u{1b}vim\n"}}),
                "Neovim",
            ),
            (
                json!({"processId": 7, "clientInfo": {"name": "\r\n"}}),
                "an editor (process 7)",
            ),
            (json!({"processId": null}), "an editor"),
        ] {
            let mut params = params;
            params["capabilities"] = json!({});
            assert_eq!(name_of(params.clone()), name, "{params}");
        }
    }
}
