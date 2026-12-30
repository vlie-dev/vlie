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
use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Serialize};

use crate::router::Router;
use crate::server::ServerState;
use crate::window::{self, Progress, ProgressReady, SyncAccepted};
use crate::workspace::SyncMode;

/// The syncs in flight, one per folder.
#[derive(Debug, Default)]
pub(crate) struct Syncs {
    /// Each folder's latest sync, by generation, until it ends.
    running: FxHashMap<PathBuf, u64>,
    next: u64,
    /// Whether a sync that ended since the last reload succeeded.
    succeeded: bool,
    /// Folders that joined the session never synced, waiting for the
    /// editor's settings.
    unsynced: Vec<PathBuf>,
    /// Folders offered their first sync, each once a session.
    offered: FxHashSet<PathBuf>,
}

/// What a sync's end asks of the server.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Ended {
    /// A later sync of the same folder runs, and its end decides.
    Superseded,
    /// Another folder's sync still runs.
    Waiting,
    /// Every sync ended and one succeeded, so the model changed.
    Reload,
    /// Every sync ended and each failed, so the model is as it was.
    Unchanged,
}

/// Notify the editor of the latest sync outcome for a workspace folder.
pub(crate) struct SyncStatusNotification;

impl Notification for SyncStatusNotification {
    type Params = SyncStatus;
    const METHOD: LspNotificationMethod<'static> = LspNotificationMethod::Custom("vlie/syncStatus");
    const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ServerToClient;
}

/// The workspace folder and outcome delivered in a sync status notification.
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SyncStatus {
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

impl Syncs {
    /// Whether a sync runs, whose end indexes the workspace again.
    pub(crate) fn in_flight(&self) -> bool {
        !self.running.is_empty()
    }

    /// Start a sync of `root`, superseding the one in flight there, and
    /// return its generation.
    pub(crate) fn start(&mut self, root: PathBuf) -> u64 {
        self.next += 1;
        self.running.insert(root, self.next);
        self.next
    }

    /// Hold the folders among `roots`, which just joined the session, that
    /// were never synced, until [`offer_first_syncs`] offers each its sync.
    pub(crate) fn queue_first_syncs(&mut self, roots: impl IntoIterator<Item = PathBuf>) {
        let unsynced = roots
            .into_iter()
            .filter(|root| vlie_project::needs_first_sync(root));
        self.unsynced.extend(unsynced);
    }

    /// The sync `generation` of `root` ended, successfully when `ok`.
    fn end(&mut self, root: &Path, generation: u64, ok: bool) -> Ended {
        if self.running.get(root) != Some(&generation) {
            return Ended::Superseded;
        }
        self.running.remove(root);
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
}

/// The user accepted the first sync offered for the folder at this root.
pub(crate) struct FirstSyncAccepted(pub(crate) PathBuf);

/// Sync the build at `root`, as the `vlie.sync` command does. An untrusted
/// folder is refused without starting a build process (REQ-0756).
pub(crate) fn request(state: &ServerState, root: PathBuf) {
    if !state.is_folder_trusted(&root) {
        log_refusal(state, &root);
        return;
    }
    let _ = state.client.emit(SyncAccepted(root));
}

/// What grants the folder at `root` trust (REQ-0757). A client that declares
/// the folder untrusted overrides the trust list, so only the editor can
/// grant it then.
fn trust_remedy(policy: vlie_project::TrustPolicy, root: &Path) -> String {
    match policy {
        vlie_project::TrustPolicy::ClientUntrusted => {
            "trust the folder in your editor, then sync again".to_owned()
        }
        vlie_project::TrustPolicy::ClientTrusted | vlie_project::TrustPolicy::UserList => {
            vlie_project::trust_grant_remedy(root)
        }
    }
}

/// Why the sync of `root` failed, with the remedy when trust refused it: the
/// trust can be revoked after the sync was accepted.
fn failure_reason(
    policy: vlie_project::TrustPolicy,
    root: &Path,
    error: &vlie_project::SyncError,
) -> String {
    if error.is_untrusted() {
        format!("{error}; {}", trust_remedy(policy, root))
    } else {
        error.to_string()
    }
}

/// Log that the folder at `root` isn't synced for want of trust.
pub(crate) fn log_refusal(state: &ServerState, root: &Path) {
    let refusal = vlie_project::untrusted_refusal(root);
    let remedy = trust_remedy(state.client_trust, root);
    window::log_error(
        &state.client,
        format!(
            "project sync of {} refused: {refusal}; {remedy}",
            root.display()
        ),
    );
}

/// Offer each newly joined folder that was never synced its first sync
/// (REQ-9953): a trusted folder set to sync automatically starts at once, and
/// any other asks the user. Each folder is offered once a session, so "Not
/// now" holds when the folder is removed and added again.
pub(crate) fn offer_first_syncs(state: &mut ServerState) {
    for root in std::mem::take(&mut state.syncs.unsynced) {
        if !state.roots.contains(&root)
            || state.syncs.running.contains_key(&root)
            || !vlie_project::needs_first_sync(&root)
            || !state.syncs.offered.insert(root.clone())
        {
            continue;
        }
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
struct Synced {
    root: PathBuf,
    generation: u64,
    result: Result<(), vlie_project::SyncError>,
    /// The builds whose sync failed when the model written is incomplete,
    /// each as its path and its error (REQ-8698).
    incomplete: Option<String>,
    /// Why the build's javac diagnostics weren't captured, when they weren't.
    capture: Option<String>,
    /// Whether the sync was asked to capture nothing, which the client's log
    /// says in place of a warning.
    capture_off: bool,
    /// The progress the sync reported on.
    progress: Progress,
}

impl Synced {
    /// Whether work observed cancellation before publishing the root model.
    fn cancelled(&self) -> bool {
        matches!(self.result, Err(vlie_project::SyncError::Cancelled))
    }
}

/// What an incomplete model's failed builds say, one `path: error` each with
/// every line of the error, or `None` for a complete model.
fn failed_builds(config: &vlie_project::ProjectConfig) -> Option<String> {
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
pub(crate) fn remove_folder(state: &mut ServerState, root: &Path) {
    let folder = crate::uri::from_path(root);
    window::clear_condition(state, &failure_key(&folder));
    window::clear_condition(state, &incomplete_key(&folder));
    state.syncs.running.remove(root);
    if !state.syncs.in_flight() {
        // The workspace folder change already reloads the published model.
        state.syncs.succeeded = false;
    }
}

fn start_sync(state: &mut ServerState, root: PathBuf) {
    if !state.roots.contains(&root) {
        return;
    }
    if !state.is_folder_trusted(&root) {
        let refusal = vlie_project::untrusted_refusal(&root);
        window::log_error(
            &state.client,
            format!("project sync of {} refused: {refusal}", root.display()),
        );
        return;
    }
    let title = format!("Syncing {}", root.display());
    let generation = state.syncs.start(root.clone());
    window::start_progress(state, &title, Sync { root, generation });
}

fn show_failure(state: &ServerState, root: PathBuf, notice: u64, message: String) {
    let client = state.client.clone();
    vlie_common::context::spawn(async move {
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
        (Err(vlie_project::SyncError::Cancelled), _) => Outcome::Cancelled,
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
pub(crate) fn register(router: &mut Router<ServerState>) {
    router.event::<FirstSyncAccepted>(|state, FirstSyncAccepted(root)| {
        // While the user decided, the folder may have left the workspace, or
        // another sync of it may have started or published its model.
        if !state.roots.contains(&root)
            || state.syncs.running.contains_key(&root)
            || !vlie_project::needs_first_sync(&root)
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
            } else if !state.syncs.running.contains_key(&root) {
                start_sync(state, root);
            }
            ControlFlow::Continue(())
        },
    );
    router.event::<ProgressReady<Sync>>(|state, ProgressReady { progress, work }| {
        let Sync { root, generation } = work;
        // The progress request may have outlived the folder or this
        // generation of its sync. Do not start a superseded build.
        if state.syncs.running.get(&root) != Some(&generation) {
            progress.end("Cancelled");
            return ControlFlow::Continue(());
        }
        let trust_policy = state.client_trust;
        let trust_config_dir = state.trust_config_dir.clone();
        let capture_mode =
            vlie_project::CaptureMode::from_enabled(state.settings.capture_build_diagnostics);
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
                let mut options = vlie_project::SyncOptions::new(root.clone())
                    .with_trust_policy(trust_policy)
                    .capture_mode(capture_mode)
                    .cancellable(progress.cancel_flag());
                if let Some(dir) = trust_config_dir {
                    options = options.with_trust_config_dir(dir);
                }
                let synced = options
                    .import_environment(&environment)
                    .and_then(|options| vlie_project::sync(&root, &options));
                let incomplete = synced.as_ref().ok().and_then(failed_builds);
                let result = synced.map(|_| ());
                // The sync says when the build's javac ran uncaptured (ADR-0592).
                let capture = result
                    .is_ok()
                    .then(|| vlie_project::sync::capture::load_captured(&root)?.report())
                    .flatten();
                let capture_off = result.is_ok()
                    && vlie_project::sync::last_capture_mode(&root)
                        == vlie_project::CaptureMode::Disabled;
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
    crate::executor::on_each_job::<Synced>(router, |state, synced| {
        let cancelled = synced.cancelled();
        synced.progress.end(match (&synced.result, cancelled) {
            (_, true) => "Cancelled",
            (Ok(()), false) => "Synced",
            (Err(_), false) => "Failed",
        });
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
        // Only a published model needs to be loaded into the database.
        let ok = synced.result.is_ok();
        let ended = state.syncs.end(&synced.root, synced.generation, ok);
        if ended != Ended::Superseded && state.roots.contains(&synced.root) {
            report_outcome(state, &synced);
        }
        // The indexing that follows a reload checks every folder again.
        if ended == Ended::Reload {
            state.reload();
        } else {
            crate::staleness::refresh(state, vec![synced.root]);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every folder's sync counts, a failure included, and the workspace is
    /// indexed again once, after the last one ends.
    #[test]
    fn the_last_folder_sync_to_end_reloads_once() {
        let mut syncs = Syncs::default();
        let a = syncs.start(PathBuf::from("/w/a"));
        let b = syncs.start(PathBuf::from("/w/b"));
        assert_eq!(syncs.end(Path::new("/w/a"), a, false), Ended::Waiting);
        assert_eq!(syncs.end(Path::new("/w/b"), b, true), Ended::Reload);

        let a = syncs.start(PathBuf::from("/w/a"));
        let b = syncs.start(PathBuf::from("/w/b"));
        assert_eq!(syncs.end(Path::new("/w/b"), b, false), Ended::Waiting);
        assert_eq!(syncs.end(Path::new("/w/a"), a, false), Ended::Unchanged);
    }

    /// A later sync of a folder supersedes the earlier one's result, and the
    /// later one's end decides.
    #[test]
    fn a_later_sync_of_a_folder_supersedes_the_earlier() {
        let mut syncs = Syncs::default();
        let first = syncs.start(PathBuf::from("/w/a"));
        let second = syncs.start(PathBuf::from("/w/a"));
        assert_eq!(syncs.end(Path::new("/w/a"), first, true), Ended::Superseded);
        assert_eq!(syncs.end(Path::new("/w/a"), second, true), Ended::Reload);
    }

    #[test]
    fn a_delayed_sync_acceptance_cannot_start_after_folder_removal() {
        let mut state = ServerState::for_test();
        let root = PathBuf::from("/w/removed");
        start_sync(&mut state, root);
        assert!(!state.syncs.in_flight());
    }

    /// REQ-8698: a model with a failed build is reported with each failed
    /// build's path and the first line of its error, and a complete one with
    /// nothing.
    #[test]
    fn an_incomplete_sync_names_its_failed_builds() {
        let mut config: vlie_project::ProjectConfig =
            serde_json::from_str(r#"{"version": 2, "modules": []}"#).unwrap();
        assert_eq!(failed_builds(&config), None);
        config.failed_builds = vec![
            vlie_project::FailedBuild {
                path: ".".into(),
                error: "* What went wrong:\nDeprecated Gradle features".into(),
                unresolved_only: false,
                downloads: Vec::new(),
            },
            vlie_project::FailedBuild {
                path: "plugin".into(),
                error: "Gradle failed: boom".into(),
                unresolved_only: false,
                downloads: Vec::new(),
            },
        ];
        assert_eq!(
            failed_builds(&config).as_deref(),
            Some(".: * What went wrong:\nDeprecated Gradle features\nplugin: Gradle failed: boom")
        );
    }
}
