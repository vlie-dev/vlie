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
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gen_lsp_types::{
    LspNotificationMethod, MessageActionItem, MessageDirection, MessageType, Notification,
    ShowMessageNotification, ShowMessageParams, ShowMessageRequest, ShowMessageRequestParams, Uri,
};
use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Serialize};
use vlie_vfs::Vfs;

use crate::router::Router;
use crate::server::ServerState;
use crate::window::{self, Progress, ProgressReady, SyncAccepted};
use crate::workspace::SyncMode;

/// The syncs in flight, one per folder.
#[derive(Debug, Default)]
pub struct Syncs {
    /// Each folder's latest sync, keyed by canonical root, with its
    /// generation and running cancellation flag until it ends.
    running: FxHashMap<PathBuf, (u64, Option<Arc<AtomicBool>>)>,
    next: u64,
    /// Whether a sync that ended since the last reload succeeded.
    succeeded: bool,
    /// Folders that joined the session never synced, waiting for the
    /// editor's settings.
    unsynced: Vec<PathBuf>,
    /// Folders offered their first sync, keyed by canonical root, each once a
    /// session.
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

impl Syncs {
    /// Whether a sync runs, whose end indexes the workspace again.
    pub fn in_flight(&self) -> bool {
        !self.running.is_empty()
    }

    fn is_running(&self, root: &Path) -> bool {
        self.running.contains_key(&Vfs::canonical_path(root))
    }

    /// Start a sync of `root`, superseding and cancelling the one in flight
    /// there, and return its generation.
    pub fn start(&mut self, root: &Path) -> u64 {
        self.next += 1;
        let key = Vfs::canonical_path(root);
        if let Some((_, Some(cancel))) = self.running.insert(key, (self.next, None)) {
            cancel.store(true, Ordering::Release);
        }
        self.next
    }

    /// Attach `cancel` to the running sync `generation` of `root`. Returns
    /// `false` when the generation was already superseded or removed.
    fn attach_cancel(&mut self, root: &Path, generation: u64, cancel: Arc<AtomicBool>) -> bool {
        let key = Vfs::canonical_path(root);
        match self.running.get_mut(&key) {
            Some((current, slot)) if *current == generation => {
                *slot = Some(cancel);
                true
            }
            _ => false,
        }
    }

    /// Cancel and drop any in-flight sync for a removed folder.
    fn remove(&mut self, root: &Path) {
        let key = Vfs::canonical_path(root);
        if let Some((_, Some(cancel))) = self.running.remove(&key) {
            cancel.store(true, Ordering::Release);
        }
        if !self.in_flight() {
            // The workspace folder change already reloads the published model.
            self.succeeded = false;
        }
    }

    /// Hold the folders among `roots`, which just joined the session, that
    /// were never synced, until [`offer_first_syncs`] offers each its sync.
    pub fn queue_first_syncs(&mut self, roots: impl IntoIterator<Item = PathBuf>) {
        let unsynced = roots
            .into_iter()
            .filter(|root| vlie_sync_dispatch::needs_first_sync(root));
        self.unsynced.extend(unsynced);
    }

    /// The sync `generation` of `root` ended, successfully when `ok`.
    fn end(&mut self, root: &Path, generation: u64, ok: bool) -> Ended {
        let key = Vfs::canonical_path(root);
        if self.running.get(&key).map(|(current, _)| *current) != Some(generation) {
            return Ended::Superseded;
        }
        self.running.remove(&key);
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

/// What grants the folder at `root` trust (REQ-0757). A client that declares
/// the folder untrusted overrides the trust list, so only the editor can
/// grant it then.
fn trust_remedy(policy: vlie_sync_dispatch::TrustPolicy, root: &Path) -> String {
    match policy {
        vlie_sync_dispatch::TrustPolicy::ClientUntrusted => {
            "trust the folder in your editor, then sync again".to_owned()
        }
        vlie_sync_dispatch::TrustPolicy::ClientTrusted | vlie_sync_dispatch::TrustPolicy::UserList => {
            vlie_sync_dispatch::trust_grant_remedy(root)
        }
    }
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

/// Build the refusal text on disk, including the selected build tool.
pub fn refusal_message(policy: vlie_sync_dispatch::TrustPolicy, root: &Path) -> String {
    let refusal = vlie_sync_dispatch::untrusted_refusal(root);
    let remedy = trust_remedy(policy, root);
    format!(
        "project sync of {} refused: {refusal}; {remedy}",
        root.display()
    )
}

/// Log that the folder at `root` isn't synced for want of trust.
pub fn log_refusal(state: &ServerState, root: &Path) {
    window::log_error(&state.client, refusal_message(state.client_trust, root));
}

/// Offer each newly joined folder that was never synced its first sync
/// (REQ-9953): a trusted folder set to sync automatically starts at once, and
/// any other asks the user. Each folder is offered once a session, so "Not
/// now" holds when the folder is removed and added again.
pub fn offer_first_syncs(state: &mut ServerState) {
    for root in std::mem::take(&mut state.syncs.unsynced) {
        let key = Vfs::canonical_path(&root);
        if !state.roots.contains(&root)
            || state.syncs.running.contains_key(&key)
            || !vlie_sync_dispatch::needs_first_sync(&root)
            || !state.syncs.offered.insert(key)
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
    result: Result<(), vlie_sync_dispatch::SyncError>,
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
        matches!(self.result, Err(vlie_sync_dispatch::SyncError::Cancelled))
    }
}

/// What an incomplete model's failed builds say, one `path: error` each with
/// every line of the error, or `None` for a complete model.
fn failed_builds(config: &vlie_sync_dispatch::ProjectConfig) -> Option<String> {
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

fn start_sync(state: &mut ServerState, root: PathBuf) {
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

fn finish_sync(state: &mut ServerState, synced: Synced) {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Every folder's sync counts, a failure included, and the workspace is
    /// indexed again once, after the last one ends.
    #[test]
    fn the_last_folder_sync_to_end_reloads_once() {
        let mut syncs = Syncs::default();
        let a = syncs.start(Path::new("/w/a"));
        let b = syncs.start(Path::new("/w/b"));
        assert_eq!(syncs.end(Path::new("/w/a"), a, false), Ended::Waiting);
        assert_eq!(syncs.end(Path::new("/w/b"), b, true), Ended::Reload);

        let a = syncs.start(Path::new("/w/a"));
        let b = syncs.start(Path::new("/w/b"));
        assert_eq!(syncs.end(Path::new("/w/b"), b, false), Ended::Waiting);
        assert_eq!(syncs.end(Path::new("/w/a"), a, false), Ended::Unchanged);
    }

    /// A later sync of a folder supersedes the earlier one's result, and the
    /// later one's end decides.
    #[test]
    fn a_later_sync_of_a_folder_supersedes_the_earlier() {
        let mut syncs = Syncs::default();
        let first = syncs.start(Path::new("/w/a"));
        let second = syncs.start(Path::new("/w/a"));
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

    #[tokio::test]
    async fn superseded_and_removed_syncs_cancel_running_flag_and_skip_staleness_and_logs() {
        let dir = tempfile::tempdir().unwrap();
        let root = Vfs::canonical_path(dir.path());
        let (client, mut wire) = crate::guard::test_wire::Wire::capture();
        let mut state = ServerState::new(client);
        state.roots.push(root.clone());

        let first = state.syncs.start(&root);
        let first_progress = Progress::unreported(state.client.clone());
        let first_cancel = first_progress.cancel_flag();
        assert!(
            state
                .syncs
                .attach_cancel(&root, first, first_cancel.clone())
        );

        // Superseding flips the running cancel flag immediately.
        let second = state.syncs.start(&root);
        assert!(first_cancel.load(Ordering::Acquire));

        let second_progress = Progress::unreported(state.client.clone());
        let second_cancel = second_progress.cancel_flag();
        assert!(
            state
                .syncs
                .attach_cancel(&root, second, second_cancel.clone())
        );

        // Superseded completion logs nothing, sends no status, and starts no staleness check.
        finish_sync(
            &mut state,
            Synced {
                root: root.clone(),
                generation: first,
                result: Err(std::io::Error::other("superseded boom").into()),
                incomplete: None,
                capture: Some("superseded uncaptured".into()),
                capture_off: true,
                progress: first_progress,
            },
        );
        assert_eq!(state.workspace.jobs.started("model freshness"), 0);

        // Removing the folder flips the running cancel flag immediately.
        remove_folder(&mut state, &root);
        state.roots.retain(|folder| folder != &root);
        assert!(second_cancel.load(Ordering::Acquire));

        // Removed completion logs nothing, sends no status, and starts no staleness check.
        finish_sync(
            &mut state,
            Synced {
                root,
                generation: second,
                result: Err(std::io::Error::other("removed boom").into()),
                incomplete: None,
                capture: Some("removed uncaptured".into()),
                capture_off: true,
                progress: second_progress,
            },
        );
        assert_eq!(state.workspace.jobs.started("model freshness"), 0);

        window::log_info(&state.client, "sync-test-sentinel");
        let sentinel = wire
            .until(|message| {
                let method = message["method"].as_str().unwrap_or_default();
                assert_ne!(
                    method, "vlie/syncStatus",
                    "superseded/removed sync must not emit syncStatus: {message}"
                );
                if method == "window/logMessage" {
                    let text = message["params"]["message"].as_str().unwrap_or_default();
                    if text == "sync-test-sentinel" {
                        return true;
                    }
                    panic!("unexpected log message for superseded/removed sync: {text}");
                }
                false
            })
            .await;
        assert_eq!(sentinel["params"]["message"], "sync-test-sentinel");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn offered_deduplicates_canonical_symlink_aliases() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        std::fs::create_dir(&real).unwrap();
        std::fs::write(real.join("pom.xml"), "<project/>").unwrap();
        let alias = dir.path().join("alias");
        std::os::unix::fs::symlink(&real, &alias).unwrap();

        let (client, mut wire) = crate::guard::test_wire::Wire::capture();
        let mut state = ServerState::new(client);
        state.roots = vec![real.clone()];
        state.syncs.queue_first_syncs([real]);
        offer_first_syncs(&mut state);
        let first_prompt = wire
            .until(|message| message["method"] == "window/showMessageRequest")
            .await;
        assert!(
            first_prompt["params"]["message"]
                .as_str()
                .unwrap()
                .contains("has not been synced")
        );
        assert_eq!(state.syncs.offered.len(), 1);

        // Re-adding the same folder through a symlink alias must not re-offer.
        state.roots = vec![alias.clone()];
        state.syncs.queue_first_syncs([alias]);
        offer_first_syncs(&mut state);
        assert_eq!(state.syncs.offered.len(), 1);

        window::log_info(&state.client, "offer-sentinel");
        let sentinel = wire
            .until(|message| {
                assert_ne!(
                    message["method"], "window/showMessageRequest",
                    "symlink alias must not trigger a second first-sync prompt: {message}"
                );
                message["method"] == "window/logMessage"
                    && message["params"]["message"] == "offer-sentinel"
            })
            .await;
        assert_eq!(sentinel["params"]["message"], "offer-sentinel");
    }

    #[tokio::test]
    async fn accepted_sync_trust_refusal_logs_remedy() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let config_dir = tempfile::tempdir().unwrap();
        let (client, mut wire) = crate::guard::test_wire::Wire::capture();
        let mut state = ServerState::new(client);
        state.roots = vec![root.clone()];
        state.client_trust = vlie_sync_dispatch::TrustPolicy::ClientUntrusted;

        start_sync(&mut state, root.clone());
        let client_log = wire
            .until(|message| message["method"] == "window/logMessage")
            .await;
        let client_text = client_log["params"]["message"].as_str().unwrap();
        assert!(
            client_text.contains("refused:")
                && client_text.contains("trust the folder in your editor, then sync again"),
            "missing client-untrusted remedy in: {client_text}"
        );

        state.client_trust = vlie_sync_dispatch::TrustPolicy::UserList;
        state.set_trust_config_dir(Some(config_dir.path().to_path_buf()));
        start_sync(&mut state, root.clone());
        let user_log = wire
            .until(|message| message["method"] == "window/logMessage")
            .await;
        let user_text = user_log["params"]["message"].as_str().unwrap();
        let expected_remedy = vlie_sync_dispatch::trust_grant_remedy(&root);
        assert!(
            user_text.contains("refused:") && user_text.contains(&expected_remedy),
            "missing user-list remedy `{expected_remedy}` in: {user_text}"
        );
    }

    /// REQ-8698: a model with a failed build is reported with each failed
    /// build's path and the first line of its error, and a complete one with
    /// nothing.
    #[test]
    fn an_incomplete_sync_names_its_failed_builds() {
        let mut config: vlie_sync_dispatch::ProjectConfig =
            serde_json::from_str(r#"{"version": 2, "modules": []}"#).unwrap();
        assert_eq!(failed_builds(&config), None);
        config.failed_builds = vec![
            vlie_sync_dispatch::FailedBuild {
                path: ".".into(),
                error: "* What went wrong:\nDeprecated Gradle features".into(),
                unresolved_only: false,
                downloads: Vec::new(),
            },
            vlie_sync_dispatch::FailedBuild {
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
