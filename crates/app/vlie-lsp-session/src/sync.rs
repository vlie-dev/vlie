// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Build syncs (REQ-9824, ADR-1130): each accepted sync runs the build tool
//! for one workspace folder off the main loop, because it takes seconds to
//! minutes, and once every folder's latest sync has ended the server
//! indexes the workspace again, once. Each sync reports cancellable
//! work-done progress, and a cancel stops its build tool (REQ-9826). A
//! folder that was never synced is offered its first sync when the session
//! starts or the folder is added (REQ-9953).

use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use gen_lsp_types::{
    LspNotificationMethod, MessageActionItem, MessageDirection, MessageType, Notification,
    ShowMessageNotification, ShowMessageParams, ShowMessageRequest, ShowMessageRequestParams, Uri,
};
use serde::{Deserialize, Serialize};
use vlie_lsp_build_state::sync::{Ended, refusal_message, trust_remedy};
use vlie_vfs::Vfs;

use crate::router::Router;
use crate::server::ServerState;
use crate::window::{self, SyncAccepted};
use crate::workspace::SyncMode;
use vlie_lsp_delivery::window::{Progress, ProgressReady};

/// Notify the editor of the latest sync outcome for a workspace folder.
pub struct SyncStatusNotification;

impl Notification for SyncStatusNotification {
    type Params = SyncStatus;
    const METHOD: LspNotificationMethod<'static> = LspNotificationMethod::Custom("vlie/syncStatus");
    const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ServerToClient;
}

/// The workspace folder and outcome delivered in a sync status notification.
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatus {
    folder_uri: Uri,
    status: Outcome,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
enum Outcome {
    Succeeded,
    Incomplete,
    Failed,
    Cancelled,
}

/// The user accepted the first sync offered for the folder at this root.
pub struct FirstSyncAccepted(pub PathBuf);

/// Sync the build at `root`, as the `vlie.sync` command does. An untrusted
/// folder is refused without starting a build process (REQ-0756).
pub fn request(state: &ServerState, root: PathBuf) {
    if !state.is_folder_trusted(&root) {
        log_refusal(state, &root);
        return;
    }
    let _ = state.client.emit(SyncAccepted(root));
}

/// Why the sync of `root` failed, with the remedy when trust refused it: the
/// trust can be revoked after the sync was accepted.
fn failure_reason(
    policy: vlie_sync_dispatch::TrustPolicy,
    root: &Path,
    error: &vlie_sync_dispatch::SyncError,
) -> String {
    if error.is_untrusted() {
        format!("{error}; {}", trust_remedy(policy, root))
    } else {
        error.to_string()
    }
}

/// Log that the folder at `root` isn't synced for want of trust.
fn log_refusal(state: &ServerState, root: &Path) {
    window::log_error(&state.client, refusal_message(state.client_trust, root));
}

/// Offer each newly joined folder that was never synced its first sync
/// (REQ-9953): a trusted folder set to sync automatically starts at once, and
/// any other asks the user. Each folder is offered once a session, so "Not
/// now" holds when the folder is removed and added again.
pub fn offer_first_syncs(state: &mut ServerState) {
    let offers = state.syncs.take_first_syncs(&state.roots);
    tracing::trace!(
        offered = state.syncs.first_offer_count(),
        "first sync offers"
    );
    for root in offers {
        if state.settings.sync == SyncMode::Automatic && state.is_folder_trusted(&root) {
            let _ = state.client.emit(SyncAccepted(root));
        } else {
            window::ask_to_first_sync(state, root);
        }
    }
}

/// A sync of the build at `root`, waiting for its progress to start.
struct Sync {
    root: PathBuf,
    generation: u64,
}

/// A pending action and the specific failure notice it answers.
struct FailurePrompt {
    root: PathBuf,
    notice: u64,
    action: FailureAction,
}

enum FailureAction {
    Retry,
    Fallback(String),
}

/// A sync of the build at `root` ended.
pub struct Synced {
    /// Workspace folder root whose sync finished.
    pub root: PathBuf,
    /// Sync generation assigned when this build started.
    pub generation: u64,
    /// Terminal outcome of the build sync invocation.
    pub result: Result<(), vlie_sync_dispatch::SyncError>,
    /// The builds whose sync failed when the model written is incomplete,
    /// each as its path and its error (REQ-8698).
    pub incomplete: Option<String>,
    /// Why the build's javac diagnostics weren't captured, when they weren't.
    pub capture: Option<String>,
    /// Whether the sync was asked to capture nothing, which the client's log
    /// says in place of a warning.
    pub capture_off: bool,
    /// The progress the sync reported on.
    pub progress: Progress,
}

impl Synced {
    /// Whether work observed cancellation before publishing the root model.
    fn cancelled(&self) -> bool {
        matches!(self.result, Err(vlie_sync_dispatch::SyncError::Cancelled))
    }
}

/// What an incomplete model's failed builds say, one `path: error` each with
/// every line of the error, or `None` for a complete model.
pub fn failed_builds(config: &vlie_sync_dispatch::ProjectConfig) -> Option<String> {
    (!config.is_complete()).then(|| {
        config
            .failed_builds
            .iter()
            .map(|b| format!("{}: {}", b.path, b.error.trim_end()))
            .collect::<Vec<_>>()
            .join("\n")
    })
}

fn failure_key(folder: &Uri) -> String {
    format!("sync-failed:{}", folder.0)
}

fn incomplete_key(folder: &Uri) -> String {
    format!("sync-incomplete:{}", folder.0)
}

/// Discard notices and pending outcomes when a workspace folder closes.
pub fn remove_folder(state: &mut ServerState, root: &Path) {
    let folder = crate::uri::from_path(root);
    window::clear_condition(state, &failure_key(&folder));
    window::clear_condition(state, &incomplete_key(&folder));
    state.syncs.remove(root);
}

/// Start an accepted sync if the folder still belongs to this editor.
pub fn start_sync(state: &mut ServerState, root: PathBuf) {
    if !state.roots.contains(&root) {
        return;
    }
    if !state.is_folder_trusted(&root) {
        log_refusal(state, &root);
        return;
    }
    let title = format!("Syncing {}", root.display());
    let generation = state.syncs.start(&root);
    window::start_progress(state, &title, Sync { root, generation });
}

fn show_failure(state: &ServerState, root: PathBuf, notice: u64, message: String) {
    let client = state.client.clone();
    vlie_runtime::context::spawn(async move {
        let answer = client
            .request::<ShowMessageRequest>(ShowMessageRequestParams {
                kind: MessageType::Error,
                message: message.clone(),
                actions: Some(
                    ["Show Log", "Retry"]
                        .into_iter()
                        .map(|title| MessageActionItem {
                            title: title.to_owned(),
                            properties: Default::default(),
                        })
                        .collect(),
                ),
            })
            .await;
        let action = match answer {
            Ok(Some(action)) if action.title == "Retry" => FailureAction::Retry,
            Err(_) => FailureAction::Fallback(message),
            _ => return,
        };
        let _ = client.emit(FailurePrompt {
            root,
            notice,
            action,
        });
    });
}

fn report_outcome(state: &mut ServerState, synced: &Synced) {
    let folder_uri = crate::uri::from_path(&synced.root);
    let failure = failure_key(&folder_uri);
    let incomplete = incomplete_key(&folder_uri);
    let status = match (&synced.result, &synced.incomplete) {
        (Err(vlie_sync_dispatch::SyncError::Cancelled), _) => Outcome::Cancelled,
        (Err(error), _) => {
            window::clear_condition(state, &incomplete);
            if let Some(notice) = state.window.show_once(&failure) {
                let reason = failure_reason(state.client_trust, &synced.root, error);
                show_failure(state, synced.root.clone(), notice, reason);
            }
            Outcome::Failed
        }
        (Ok(()), Some(failed)) => {
            window::clear_condition(state, &failure);
            let message = format!(
                "Project sync of {} wrote an incomplete model. Failed builds:\n{failed}",
                synced.root.display()
            );
            if state.window.shown(&incomplete).is_some() {
                window::log_warning(&state.client, message);
            } else {
                window::show_once(state, &incomplete, message);
            }
            Outcome::Incomplete
        }
        (Ok(()), None) => {
            window::clear_condition(state, &failure);
            window::clear_condition(state, &incomplete);
            Outcome::Succeeded
        }
    };
    let _ = state
        .client
        .notify::<SyncStatusNotification>(SyncStatus { folder_uri, status });
}

/// Register the sync handlers.
pub fn register(router: &mut Router<ServerState>) {
    router.event::<FirstSyncAccepted>(|state, FirstSyncAccepted(root)| {
        // While the user decided, the folder may have left the workspace, or
        // another sync of it may have started or published its model.
        if !state.roots.contains(&root)
            || state.syncs.is_running(&root)
            || !vlie_sync_dispatch::needs_first_sync(&root)
        {
            window::trace(
                state,
                format!("first sync of {} is no longer needed", root.display()),
                String::new,
            );
        } else {
            request(state, root);
        }
        ControlFlow::Continue(())
    });
    router.event::<SyncAccepted>(|state, SyncAccepted(root)| {
        start_sync(state, root);
        ControlFlow::Continue(())
    });
    router.event::<FailurePrompt>(
        |state,
         FailurePrompt {
             root,
             notice,
             action,
         }| {
            if !state.roots.contains(&root)
                || state
                    .window
                    .shown(&failure_key(&crate::uri::from_path(&root)))
                    != Some(notice)
            {
                return ControlFlow::Continue(());
            }
            if let FailureAction::Fallback(message) = action {
                let _ = state
                    .client
                    .notify::<ShowMessageNotification>(ShowMessageParams {
                        kind: MessageType::Error,
                        message,
                    });
            } else if !state.is_folder_trusted(&root) {
                log_refusal(state, &root);
            } else if !state.syncs.is_running(&root) {
                start_sync(state, root);
            }
            ControlFlow::Continue(())
        },
    );
    router.event::<ProgressReady<Sync>>(|state, ProgressReady { progress, work }| {
        let Sync { root, generation } = work;
        let cancel = progress.cancel_flag();
        // The progress request may have outlived the folder or this
        // generation of its sync. Do not start a superseded build.
        if !state.syncs.attach_cancel(&root, generation, cancel.clone()) {
            progress.end("Cancelled");
            return ControlFlow::Continue(());
        }
        let trust_policy = state.client_trust;
        let trust_config_dir = state.trust_config_dir.clone();
        let capture_mode =
            vlie_sync_dispatch::CaptureMode::from_enabled(state.settings.capture_build_diagnostics);
        let environment = state.settings.sync_environment.clone();
        // A client tracing the server sees a sync begin whatever the build
        // tool then does, which can take minutes (REQ-9821).
        window::trace(
            state,
            format!("project sync of {} started", root.display()),
            String::new,
        );
        let failed_root = root.clone();
        let failed_progress = progress.clone();
        crate::executor::spawn_external_job(
            state,
            "project sync",
            move || {
                let mut options = vlie_sync_dispatch::SyncOptions::new(root.clone())
                    .with_trust_policy(trust_policy)
                    .capture_mode(capture_mode)
                    .cancellable(cancel);
                if let Some(dir) = trust_config_dir {
                    options = options.with_trust_config_dir(dir);
                }
                let synced = options
                    .import_environment(&environment)
                    .and_then(|options| vlie_sync_dispatch::sync(&root, &options));
                let incomplete = synced.as_ref().ok().and_then(failed_builds);
                let result = synced.map(|_| ());
                // The sync says when the build's javac ran uncaptured (ADR-0592).
                let capture = result
                    .is_ok()
                    .then(|| vlie_sync_dispatch::sync::capture::load_captured(&root)?.report())
                    .flatten();
                let capture_off = result.is_ok()
                    && vlie_sync_dispatch::sync::last_capture_mode(&root)
                        == vlie_sync_dispatch::CaptureMode::Disabled;
                Synced {
                    root,
                    generation,
                    result,
                    incomplete,
                    capture,
                    capture_off,
                    progress,
                }
            },
            move |message| Synced {
                root: failed_root,
                generation,
                result: Err(std::io::Error::other(message).into()),
                incomplete: None,
                capture: None,
                capture_off: false,
                progress: failed_progress,
            },
        );
        ControlFlow::Continue(())
    });
    // Each folder's sync is a job of its own, so every result comes here and
    // `Syncs` tells a superseded one apart.
    crate::executor::on_each_job::<Synced>(router, finish_sync);
}

/// Apply a completed build sync to its originating folder.
pub fn finish_sync(state: &mut ServerState, synced: Synced) {
    let cancelled = synced.cancelled();
    synced.progress.end(match (&synced.result, cancelled) {
        (_, true) => "Cancelled",
        (Ok(()), false) => "Synced",
        (Err(_), false) => "Failed",
    });
    // Only a published model needs to be loaded into the database.
    let ok = synced.result.is_ok();
    let ended = state.syncs.end(&synced.root, synced.generation, ok);
    let canonical = Vfs::canonical_path(&synced.root);
    let active = ended != Ended::Superseded
        && state
            .roots
            .iter()
            .any(|root| Vfs::canonical_path(root) == canonical);
    if active {
        if let Err(e) = &synced.result
            && !cancelled
        {
            let reason = failure_reason(state.client_trust, &synced.root, e);
            window::log_error(
                &state.client,
                format!("project sync of {} failed: {reason}", synced.root.display()),
            );
        }
        if let Some(capture) = &synced.capture {
            window::log_warning(
                &state.client,
                format!("project sync of {}: {capture}", synced.root.display()),
            );
        }
        if synced.capture_off {
            window::log_info(
                &state.client,
                format!(
                    "project sync of {}: build compiler diagnostics are not captured \
                     (capture is off); set vlie.captureBuildDiagnostics to true and sync \
                     again to collect them",
                    synced.root.display()
                ),
            );
        }
        report_outcome(state, &synced);
    }
    // The indexing that follows a reload checks every folder again.
    if ended == Ended::Reload {
        state.reload();
    } else if active {
        crate::staleness::refresh(state, vec![synced.root]);
    }
}
