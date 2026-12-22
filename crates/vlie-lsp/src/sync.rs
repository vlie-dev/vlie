// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Build syncs (REQ-9824, ADR-1130): each accepted sync runs the build tool
//! for one workspace folder off the main loop, because it takes seconds to
//! minutes, and once every folder's latest sync has ended the server
//! indexes the workspace again, once. Each sync reports cancellable
//! work-done progress, and a cancel stops its build tool (REQ-9826).

use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use rustc_hash::FxHashMap;

use crate::router::Router;
use crate::server::ServerState;
use crate::window::{self, Progress, ProgressReady, SyncAccepted};

/// The syncs in flight, one per folder.
#[derive(Debug, Default)]
pub(crate) struct Syncs {
    /// Each folder's latest sync, by generation, until it ends.
    running: FxHashMap<PathBuf, u64>,
    next: u64,
    /// Whether a sync that ended since the last reload succeeded.
    succeeded: bool,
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

/// A sync of the build at `root`, waiting for its progress to start.
struct Sync {
    root: PathBuf,
    generation: u64,
}

/// A sync of the build at `root` ended.
struct Synced {
    root: PathBuf,
    generation: u64,
    result: Result<(), vlie_project::SyncError>,
    /// The builds whose sync failed when the model written is incomplete,
    /// each as its path and the first line of its error (REQ-8698).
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

/// Register the sync handlers.
pub(crate) fn register(router: &mut Router<ServerState>) {
    router.event::<SyncAccepted>(|state, SyncAccepted(root)| {
        let title = format!("Syncing {}", root.display());
        let generation = state.syncs.start(root.clone());
        window::start_progress(state, &title, Sync { root, generation });
        ControlFlow::Continue(())
    });
    router.event::<ProgressReady<Sync>>(|state, ProgressReady { progress, work }| {
        let Sync { root, generation } = work;
        let trust_policy = state.client_trust;
        let trust_config_dir = state.trust_config_dir.clone();
        let capture_mode =
            vlie_project::CaptureMode::from_enabled(state.settings.capture_build_diagnostics);
        // A client tracing the server sees a sync begin whatever the build
        // tool then does, which can take minutes (REQ-9821).
        window::trace(
            state,
            format!("project sync of {} started", root.display()),
            String::new,
        );
        let failed_root = root.clone();
        let failed_progress = progress.clone();
        crate::executor::spawn_disk_job(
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
                let synced = vlie_project::sync(&root, &options);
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
            window::log_error(
                &state.client,
                format!("project sync of {} failed: {e}", synced.root.display()),
            );
        }
        if let Some(failed) = &synced.incomplete {
            window::log_warning(
                &state.client,
                format!(
                    "project sync of {} wrote an incomplete model, as these builds are incomplete:\n\
                     {failed}\nfix them and run `vlie sync --resync`",
                    synced.root.display()
                ),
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
        if ended == Ended::Reload {
            state.reload();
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
            },
            vlie_project::FailedBuild {
                path: "plugin".into(),
                error: "Gradle failed: boom".into(),
                unresolved_only: false,
            },
        ];
        assert_eq!(
            failed_builds(&config).as_deref(),
            Some(".: * What went wrong:\nDeprecated Gradle features\nplugin: Gradle failed: boom")
        );
    }
}
