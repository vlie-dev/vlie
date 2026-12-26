// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Coordinate editor edits and the atomic disk writer after snapshot release.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rustc_hash::FxHashSet;
use vlie_common::ContentHash;
use vlie_lsp::session::{ApplyFailure, OpenBuffer};
use vlie_workspace::write::{UnsavedBuffer, WriteError, WriteOptions};

use super::{EditorSnapshot, Prepared};

type SessionEdits = Vec<(OpenBuffer, String)>;

/// Allow a client time to publish the version of an accepted edit.
const PUBLICATION_BOUND: Duration = Duration::from_secs(5);
/// Check the actor's published buffers without occupying its writer turn.
const PUBLICATION_POLL: Duration = Duration::from_millis(10);

#[derive(Debug, thiserror::Error)]
enum SplitError {
    #[error("{session} changed its open buffer {} since the snapshot", path.display())]
    Changed { session: String, path: PathBuf },
    #[error("{session} holds {} open; close it before a resource operation", path.display())]
    Resource { session: String, path: PathBuf },
    #[error("{session} does not support versioned workspace/applyEdit for {}", path.display())]
    Unsupported { session: String, path: PathBuf },
    #[error("{session} holds different text for {}", path.display())]
    Different { session: String, path: PathBuf },
    #[error(transparent)]
    Writer(Box<WriteError>),
}

impl SplitError {
    fn status(&self) -> &'static str {
        match self {
            Self::Changed { .. } | Self::Different { .. } => "conflict",
            _ => "refused",
        }
    }
}

#[derive(Debug, thiserror::Error)]
enum RollbackError {
    #[error("{0} did not publish the applied buffer versions")]
    Unpublished(String),
    #[error(transparent)]
    Apply(#[from] ApplyFailure),
}

impl Prepared {
    pub(super) fn commit_editor(
        &mut self,
        root: &Path,
        options: &WriteOptions,
        snapshot: &EditorSnapshot,
        cancelled: &AtomicBool,
    ) {
        vlie_common::context::without(|| {
            tracing::debug!(target: vlie_lsp::logging::DAEMON_TARGET, "a prepared transaction awaits editor admission");
        });
        let Some(_admitted) = snapshot.actor.admit_commit(cancelled) else {
            self.fail("refused", "commit cancelled before admission".to_owned());
            return;
        };
        let groups = match self.split(snapshot) {
            Ok(groups) => groups,
            Err(error) => {
                self.fail(error.status(), error.to_string());
                return;
            }
        };
        if !options.allow_dirty
            && !groups.is_empty()
            && let Err(error) = vlie_workspace::write::check_dirty_paths(
                root,
                groups
                    .iter()
                    .flatten()
                    .map(|(buffer, _)| buffer.path.as_path()),
                options.trust_config_dir.as_deref(),
            )
        {
            self.record_write(Err(error));
            return;
        }
        if let Err(error) = vlie_workspace::write::preflight_batch(root, &self.batch, options) {
            self.record_write(Err(error));
            return;
        }
        if cancelled.load(Ordering::Acquire) {
            self.fail(
                "refused",
                "commit cancelled before sending editor edits".to_owned(),
            );
            return;
        }
        // An empty editor part still checks for newly opened buffers at the
        // disk writer's final preflight.
        let runtime = match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(runtime) => runtime,
            Err(error) => {
                self.fail("refused", error.to_string());
                return;
            }
        };
        let mut applied = Vec::new();
        for edits in &groups {
            if let Err(error) = runtime.block_on(OpenBuffer::apply(edits)) {
                if error.applied_prefix != 0 {
                    applied.push(&edits[..error.applied_prefix]);
                }
                let restored = rollback(&runtime, snapshot, &applied);
                self.finish_failure("conflict", error.to_string(), &restored);
                return;
            }
            applied.push(edits.as_slice());
        }
        let result = vlie_workspace::write::write_batch(root, &self.batch, options, |paths| {
            let mut held =
                crate::editor_session::unsaved_buffers(&vlie::daemon::endpoint()?, paths)?;
            // A buffer opened after the snapshot must not be overwritten even
            // when its current text still matches disk.
            held.extend(
                snapshot
                    .actor
                    .open_buffers()
                    .into_iter()
                    .filter(|buffer| {
                        paths.contains(&buffer.path)
                            && !snapshot.buffers.iter().any(|pinned| {
                                !pinned.supports_versioned_edit() && pinned.same_revision(buffer)
                            })
                    })
                    .map(|buffer| UnsavedBuffer {
                        path: buffer.path,
                        session: buffer.session,
                    }),
            );
            Ok(held)
        });
        match result {
            Ok(_) | Err(WriteError::CleanupFailed { .. }) => self.record_write(result),
            Err(error) => {
                if applied.is_empty() {
                    self.record_write(Err(error));
                    return;
                }
                let status = if matches!(error, WriteError::RestoreIncomplete { .. }) {
                    "restore_incomplete"
                } else {
                    "rolled_back"
                };
                let restored = rollback(&runtime, snapshot, &applied);
                self.finish_failure(status, error.to_string(), &restored);
            }
        }
    }

    fn fail(&mut self, status: &'static str, error: String) {
        self.report.status = status;
        self.report.error = Some(error);
    }

    fn finish_failure(&mut self, status: &'static str, error: String, failures: &[RollbackError]) {
        if failures.is_empty() {
            self.fail(status, error);
        } else {
            let restore = failures
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; ");
            self.fail(
                "restore_incomplete",
                format!("{error}; inverse editor edit failed: {restore}"),
            );
        }
    }

    /// Partition replacements by the connection that owns each open buffer.
    /// Resource operations require disk ownership, so refuse them when an
    /// editor holds either endpoint open.
    fn split(&mut self, snapshot: &EditorSnapshot) -> Result<Vec<SessionEdits>, SplitError> {
        let touched: FxHashSet<_> = self.batch.touched_paths().collect();
        let pinned: Vec<_> = snapshot
            .buffers
            .iter()
            .filter(|b| touched.contains(b.path.as_path()))
            .collect();
        let current = snapshot.actor.open_buffers();
        let current: Vec<_> = current
            .iter()
            .filter(|b| touched.contains(b.path.as_path()))
            .collect();
        if let Some(buffer) = pinned.iter().chain(current.iter()).find(|buffer| {
            !pinned.iter().any(|b| b.same_revision(buffer))
                || !current.iter().any(|b| b.same_revision(buffer))
        }) {
            return Err(SplitError::Changed {
                session: buffer.session.clone(),
                path: buffer.path.clone(),
            });
        }
        let unsaved = snapshot.actor.unsaved_overlays();
        let mut groups: Vec<SessionEdits> = Vec::new();
        for buffer in pinned {
            let replacement = self
                .batch
                .replacements
                .iter()
                .find(|r| r.path == buffer.path);
            let Some(replacement) = replacement.filter(|_| {
                !self
                    .batch
                    .moves
                    .iter()
                    .any(|m| m.from == buffer.path || m.to == buffer.path)
                    && !self.batch.deletes.iter().any(|d| d.path == buffer.path)
                    && !self.batch.creates.iter().any(|c| c.path == buffer.path)
            }) else {
                return Err(SplitError::Resource {
                    session: buffer.session.clone(),
                    path: buffer.path.clone(),
                });
            };
            if !buffer.supports_versioned_edit()
                && unsaved
                    .iter()
                    .any(|held| held.path == buffer.path && held.session == buffer.session)
            {
                return Err(SplitError::Unsupported {
                    session: buffer.session.clone(),
                    path: buffer.path.clone(),
                });
            }
            if ContentHash::of(&buffer.text) != replacement.expected_hash {
                return Err(SplitError::Different {
                    session: buffer.session.clone(),
                    path: buffer.path.clone(),
                });
            }
            // A saved buffer of a legacy client retains the ordinary disk path.
            if !buffer.supports_versioned_edit() {
                continue;
            }
            if let Some(group) = groups
                .last_mut()
                .filter(|group| group[0].0.owner == buffer.owner)
            {
                group.push((buffer.clone(), replacement.new_text.clone()));
            } else {
                groups.push(vec![(buffer.clone(), replacement.new_text.clone())]);
            }
        }
        let editor_paths: FxHashSet<_> = groups
            .iter()
            .flatten()
            .map(|(buffer, _)| buffer.path.clone())
            .collect();
        // Consult the daemon for independent worker or folderless buffers too.
        if !editor_paths.is_empty() {
            let paths: Vec<_> = touched.iter().map(|path| path.to_path_buf()).collect();
            let mut attached = unsaved;
            attached.retain(|buffer| editor_paths.contains(&buffer.path));
            let found = vlie::daemon::endpoint()
                .and_then(|endpoint| crate::editor_session::unsaved_buffers(&endpoint, &paths))
                .map_err(|source| {
                    SplitError::Writer(Box::new(WriteError::UnsavedQuery { source }))
                })?;
            for buffer in found {
                if let Some(index) = attached.iter().position(|known| *known == buffer) {
                    attached.swap_remove(index);
                } else {
                    return Err(SplitError::Writer(Box::new(WriteError::UnsavedBuffers {
                        buffers: vec![buffer],
                    })));
                }
            }
        }
        self.batch
            .replacements
            .retain(|replacement| !editor_paths.contains(&replacement.path));
        Ok(groups)
    }
}

fn rollback(
    runtime: &tokio::runtime::Runtime,
    snapshot: &EditorSnapshot,
    applied: &[&[(OpenBuffer, String)]],
) -> Vec<RollbackError> {
    let mut failures = Vec::new();
    for group in applied.iter().rev() {
        let deadline = Instant::now() + PUBLICATION_BOUND;
        let changed: Vec<_> = group
            .iter()
            .filter(|(before, after)| before.text.as_ref() != after)
            .collect();
        let inverse = loop {
            let current = snapshot.actor.open_buffers();
            let inverse: SessionEdits = changed
                .iter()
                .filter_map(|(before, after)| {
                    let buffer = current.iter().find(|buffer| {
                        buffer.owner == before.owner
                            && buffer.path == before.path
                            && buffer.version > before.version
                            && buffer.text.as_ref() == after
                    })?;
                    Some((buffer.clone(), before.text.to_string()))
                })
                .collect();
            if inverse.len() == changed.len() || Instant::now() >= deadline {
                break inverse;
            }
            std::thread::sleep(PUBLICATION_POLL);
        };
        if inverse.len() != changed.len() {
            failures.push(RollbackError::Unpublished(group[0].0.session.clone()));
        }
        if let Err(error) = runtime.block_on(OpenBuffer::apply(&inverse)) {
            failures.push(RollbackError::Apply(error));
        }
    }
    failures
}
