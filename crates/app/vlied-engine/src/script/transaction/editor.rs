// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Coordinate editor edits and the atomic disk writer after snapshot release.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_core::ContentHash;
use vlie_lsp_editor_state::versioned_edits::{ApplyFailure, OpenBuffer};
use vlie_workspace_writes::write::{UnsavedBuffer, WriteError, WriteOptions};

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
        vlie_runtime::context::without(|| {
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
            && let Err(error) = vlie_workspace_writes::write::check_dirty_paths(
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
        if let Err(error) =
            vlie_workspace_writes::write::preflight_batch(root, &self.batch, options)
        {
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
        let pinned = BufferIndex::new(snapshot.buffers.iter());
        let result =
            vlie_workspace_writes::write::write_batch(root, &self.batch, options, |paths| {
                let mut held =
                    crate::editor_session::unsaved_buffers(&vlie::daemon::endpoint()?, paths)?;
                let paths: FxHashSet<_> = paths.iter().map(PathBuf::as_path).collect();
                // A buffer opened after the snapshot must not be overwritten even
                // when its current text still matches disk.
                held.extend(
                    snapshot
                        .actor
                        .open_buffers()
                        .into_iter()
                        .filter(|buffer| {
                            paths.contains(buffer.path.as_path())
                                && !pinned.get(buffer).is_some_and(|pinned| {
                                    !pinned.supports_versioned_edit()
                                        && pinned.same_revision(buffer)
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
        if let Some(buffer) = changed_buffer(&pinned, &current) {
            return Err(SplitError::Changed {
                session: buffer.session.clone(),
                path: buffer.path.clone(),
            });
        }
        let unsaved = snapshot.actor.unsaved_overlays();
        let unsaved_keys: FxHashSet<_> = unsaved
            .iter()
            .map(|buffer| (buffer.path.as_path(), buffer.session.as_str()))
            .collect();
        let replacements: FxHashMap<_, _> = self
            .batch
            .replacements
            .iter()
            .map(|replacement| (replacement.path.as_path(), replacement))
            .collect();
        let resources: FxHashSet<_> = self
            .batch
            .moves
            .iter()
            .flat_map(|movement| [movement.from.as_path(), movement.to.as_path()])
            .chain(
                self.batch
                    .deletes
                    .iter()
                    .map(|delete| delete.path.as_path()),
            )
            .chain(
                self.batch
                    .creates
                    .iter()
                    .map(|create| create.path.as_path()),
            )
            .collect();
        let mut groups: Vec<SessionEdits> = Vec::new();
        for buffer in pinned {
            let path = buffer.path.as_path();
            let Some(replacement) = replacements.get(path).filter(|_| !resources.contains(path))
            else {
                return Err(SplitError::Resource {
                    session: buffer.session.clone(),
                    path: buffer.path.clone(),
                });
            };
            if !buffer.supports_versioned_edit()
                && unsaved_keys.contains(&(path, buffer.session.as_str()))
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
            .map(|(buffer, _)| buffer.path.as_path())
            .collect();
        // Consult the daemon for independent worker or folderless buffers too.
        if !editor_paths.is_empty() {
            let paths: Vec<_> = touched.iter().map(|path| path.to_path_buf()).collect();
            // Match the multiset of attached unsaved buffers. A second
            // occurrence from an independent session must still be refused.
            let mut attached = FxHashMap::<_, Cell<usize>>::default();
            for buffer in &unsaved {
                if editor_paths.contains(buffer.path.as_path()) {
                    let count = attached
                        .entry((buffer.path.as_path(), buffer.session.as_str()))
                        .or_default();
                    count.set(count.get() + 1);
                }
            }
            let found = vlie::daemon::endpoint()
                .and_then(|endpoint| crate::editor_session::unsaved_buffers(&endpoint, &paths))
                .map_err(|source| {
                    SplitError::Writer(Box::new(WriteError::UnsavedQuery { source }))
                })?;
            for buffer in found {
                if let Some(count) = attached
                    .get(&(buffer.path.as_path(), buffer.session.as_str()))
                    .filter(|count| count.get() > 0)
                {
                    count.set(count.get() - 1);
                } else {
                    return Err(SplitError::Writer(Box::new(WriteError::UnsavedBuffers {
                        buffers: vec![buffer],
                    })));
                }
            }
        }
        self.batch
            .replacements
            .retain(|replacement| !editor_paths.contains(replacement.path.as_path()));
        Ok(groups)
    }
}

#[cfg(test)]
thread_local! {
    static REVISION_LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Index a publication by the connection and canonical path that own each
/// document. `same_revision` still checks the private stamp, version and text.
struct BufferIndex<'a> {
    buffers: FxHashMap<(u64, &'a Path), &'a OpenBuffer>,
}

impl<'a> BufferIndex<'a> {
    fn new(buffers: impl IntoIterator<Item = &'a OpenBuffer>) -> Self {
        Self {
            buffers: buffers
                .into_iter()
                .map(|buffer| ((buffer.owner, buffer.path.as_path()), buffer))
                .collect(),
        }
    }

    fn get(&self, buffer: &OpenBuffer) -> Option<&'a OpenBuffer> {
        #[cfg(test)]
        REVISION_LOOKUPS.with(|lookups| lookups.set(lookups.get() + 1));
        self.buffers
            .get(&(buffer.owner, buffer.path.as_path()))
            .copied()
    }
}

/// The first touched buffer that is not present at the same revision in both
/// the snapshot and the latest editor publication.
fn changed_buffer<'a>(
    pinned: &[&'a OpenBuffer],
    current: &[&'a OpenBuffer],
) -> Option<&'a OpenBuffer> {
    let current_index = BufferIndex::new(current.iter().copied());
    if let Some(buffer) = pinned.iter().copied().find(|buffer| {
        !current_index
            .get(buffer)
            .is_some_and(|current| current.same_revision(buffer))
    }) {
        return Some(buffer);
    }
    // All pinned buffers were already compared. Now only newly opened
    // connection/path pairs can invalidate the snapshot.
    let pinned_index = BufferIndex::new(pinned.iter().copied());
    current
        .iter()
        .copied()
        .find(|buffer| pinned_index.get(buffer).is_none())
}

#[cfg(test)]
pub fn assert_buffer_revision_work(buffer: &OpenBuffer) {
    let pinned: Vec<_> = (0..128)
        .map(|id| {
            let mut candidate = buffer.clone();
            candidate.path = buffer.path.with_file_name(format!("F{id}.java"));
            candidate
        })
        .collect();
    let mut current = pinned.clone();
    let pinned_refs: Vec<_> = pinned.iter().collect();
    REVISION_LOOKUPS.with(|lookups| lookups.set(0));
    assert!(changed_buffer(&pinned_refs, &current.iter().collect::<Vec<_>>()).is_none());
    assert_eq!(
        REVISION_LOOKUPS.with(std::cell::Cell::get),
        pinned.len() * 2
    );
    current[5].version += 1;
    assert_eq!(
        changed_buffer(&pinned_refs, &current.iter().collect::<Vec<_>>())
            .unwrap()
            .path,
        pinned[5].path
    );
    current[5] = pinned[5].clone();
    current[19].text = "changed".into();
    assert_eq!(
        changed_buffer(&pinned_refs, &current.iter().collect::<Vec<_>>())
            .unwrap()
            .path,
        pinned[19].path
    );
    current[19] = pinned[19].clone();
    current.remove(22);
    assert_eq!(
        changed_buffer(&pinned_refs, &current.iter().collect::<Vec<_>>())
            .unwrap()
            .path,
        pinned[22].path
    );
    current.insert(22, pinned[22].clone());
    let mut other_connection = pinned[0].clone();
    other_connection.owner += 1;
    current.push(other_connection);
    assert_eq!(
        changed_buffer(&pinned_refs, &current.iter().collect::<Vec<_>>())
            .unwrap()
            .owner,
        pinned[0].owner + 1
    );
    let applied: Vec<_> = pinned
        .iter()
        .map(|buffer| (buffer.clone(), "applied".to_owned()))
        .collect();
    let mut published = pinned.clone();
    for buffer in &mut published {
        buffer.version += 1;
        buffer.text = "applied".into();
    }
    published[3].version -= 1;
    published[4].text = "user change".into();
    published[5].owner += 1;
    REVISION_LOOKUPS.with(|lookups| lookups.set(0));
    let inverse = inverse_edits(&applied.iter().collect::<Vec<_>>(), &published);
    assert_eq!(REVISION_LOOKUPS.with(std::cell::Cell::get), pinned.len());
    assert_eq!(inverse.len(), pinned.len() - 3);
    for (buffer, text) in inverse {
        assert_eq!(text, pinned[0].text.as_ref());
        assert!(![&pinned[3].path, &pinned[4].path, &pinned[5].path].contains(&&buffer.path));
    }
}

/// Match each applied document to its latest published version and text.
fn inverse_edits(changed: &[&(OpenBuffer, String)], current: &[OpenBuffer]) -> SessionEdits {
    let index = BufferIndex::new(current.iter());
    changed
        .iter()
        .filter_map(|(before, after)| {
            let buffer = index.get(before).filter(|buffer| {
                buffer.version > before.version && buffer.text.as_ref() == after
            })?;
            Some((buffer.clone(), before.text.to_string()))
        })
        .collect()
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
            let inverse = inverse_edits(&changed, &current);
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
