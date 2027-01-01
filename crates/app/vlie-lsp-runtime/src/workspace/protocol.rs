// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Register workspace folders, settings, file-operation and watch messages.

use std::ops::ControlFlow;
use std::path::PathBuf;

use gen_lsp_types::{
    DidChangeConfigurationNotification, DidChangeWatchedFilesNotification,
    DidChangeWorkspaceFoldersNotification, FileChangeType, Uri,
};
use serde_json::Value;
use vlie_vfs::ChangeKind;

use crate::router::Router;
use crate::server::ServerState;
use crate::uri;

use super::settings::{ConfigurationRegistered, SettingsArrived, apply_settings};
use super::{EditorSettings, files_changed, request_configuration};

fn path_of(uri: &Uri) -> Option<PathBuf> {
    uri::to_path(uri)
}

/// Register the workspace handlers.
pub fn register(router: &mut Router<ServerState>) {
    router
        .notification::<DidChangeWorkspaceFoldersNotification>(|state, params| {
            let removed: Vec<PathBuf> = params
                .event
                .removed
                .iter()
                .filter_map(|f| path_of(&f.uri))
                .collect();
            let mut local = state
                .connection_roots
                .clone()
                .unwrap_or_else(|| state.roots.clone());
            if !removed.is_empty() || !params.event.added.is_empty() {
                state.folder_generation += 1;
            }
            local.retain(|root| !removed.contains(root));
            for root in &removed {
                crate::sync::remove_folder(state, root);
            }
            let kept = local.len();
            for folder in &params.event.added {
                if let Some(path) = path_of(&folder.uri)
                    && !local.contains(&path)
                {
                    local.push(path);
                }
            }
            state.connection_roots = Some(local.clone());
            state.roots = local;
            if let Err(refused) = state.publish_roots() {
                // The folders it had stay, without the ones asked for.
                state.roots.truncate(kept);
                state.connection_roots = Some(state.roots.clone());
                crate::window::show_warning(&state.client, refused.to_string());
                if let Err(refused) = state.publish_roots() {
                    tracing::warn!("{refused}");
                }
            } else {
                let added = state.roots[kept..].to_vec();
                state.syncs.queue_first_syncs(added);
            }
            // An empty folder notification also requests a reload
            // (including newly available source attachments).
            if !state.register_connection() {
                state.reload();
            }
            request_configuration(state);
            ControlFlow::Continue(())
        })
        .notification::<DidChangeConfigurationNotification>(|state, params| {
            if state.client.filter().negotiated().configuration {
                request_configuration(state);
            } else {
                let section = params.settings.get("vlie").cloned().unwrap_or(Value::Null);
                apply_settings(state, EditorSettings::from_sections(&[section]));
            }
            ControlFlow::Continue(())
        })
        .event::<ConfigurationRegistered>(|state, _| {
            state.configuration_registration_pending = false;
            if state.client.filter().negotiated().configuration {
                request_configuration(state);
            }
            ControlFlow::Continue(())
        })
        .event::<SettingsArrived>(|state, SettingsArrived { request, sections }| {
            // An answer to an earlier request may describe other folders,
            // and the latest one is still to come.
            if request != state.configuration_requests {
                return ControlFlow::Continue(());
            }
            if let Some(sections) = sections {
                apply_settings(state, EditorSettings::from_sections(&sections));
            }
            // Whether a first sync starts at once depends on `vlie.sync`.
            crate::sync::offer_first_syncs(state);
            ControlFlow::Continue(())
        })
        .notification::<DidChangeWatchedFilesNotification>(|state, params| {
            let changes = params.changes.into_iter().filter_map(|change| {
                let kind = match change.kind {
                    FileChangeType::Created => ChangeKind::Created,
                    FileChangeType::Deleted => ChangeKind::Deleted,
                    FileChangeType::Changed => ChangeKind::Modified,
                    _ => return None,
                };
                path_of(&change.uri).map(|path| (path, kind))
            });
            files_changed(state, changes);
            ControlFlow::Continue(())
        });
}

