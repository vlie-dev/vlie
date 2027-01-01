// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Script calls on the analysis a daemon retains: that of a command session,
//! or that of an attached editor.

use std::convert::Infallible;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use parking_lot::Mutex;

use vlie_analysis::DriverError;
use vlie_lsp::session::{CommandSnapshot, Isolation, SessionEndpoint, SessionError, TextSource};
use vlie_salsa::{DiagnosticsConfig, VlieDatabase};
use vlie_script::{RunOutput, ScriptError, StagedTurns};
use vlie_vfs::Vfs;
use vlie_workspace::SourceLayout;

use super::WorkspaceSession;
use super::editor::snapshot_result;
use crate::overlay::CreatedFiles;
use crate::script::gate::{Admitted, Gated, conclude, staging_mode, transaction_of};
use crate::script::live::Revision;
use crate::script::staged_turns::{EditorTurns, SessionTurns};
use crate::script::{
    CheckSettings, OpenError, ScriptCall, ScriptRun, apply_buffers, finish_staged, limits_of,
    run_on,
};
use crate::{CheckError, Sources};

#[cfg(test)]
mod tests;

/// The state an attempt of a run reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunSource {
    /// The session, which was loaded before the call.
    WarmSession,
    /// The session, which the call loaded.
    ColdSession,
    /// The workspace an editor works on.
    Editor,
    /// A copy of that workspace, for a run an edit restarted.
    EditorCopy,
}

impl fmt::Display for RunSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::WarmSession => "a warm session",
            Self::ColdSession => "a cold session",
            Self::Editor => "the editor's workspace",
            Self::EditorCopy => "a copy of the editor's workspace",
        })
    }
}

/// A run on an editor's workspace.
pub struct EditorRun {
    /// What the script gave.
    pub output: RunOutput,
    /// The files whose text in the editor differs from the disk.
    pub unsaved: Vec<PathBuf>,
}

impl WorkspaceSession {
    /// Runs a script on this session once it reflects what is on disk. Each
    /// file of `buffers` has that text in place of what was saved, and the
    /// session then keeps nothing of the call. Each warning goes to
    /// `on_warning`, and the state the script reads goes to `on_start` once
    /// it is ready.
    ///
    /// The run reads one state from start to end, and a transform's semantic
    /// gate then takes the session's write turn. A cancelled run or gate
    /// leaves the session warm, and a cancelled load leaves it empty.
    ///
    /// # Errors
    ///
    /// Returns an error as [`ScriptWorkspace::open`] does.
    ///
    /// # Panics
    ///
    /// Re-raises a panic of the analysis. The session may then hold half a
    /// change, so its owner must replace it.
    ///
    /// [`ScriptWorkspace::open`]: crate::script::ScriptWorkspace::open
    pub fn run_script(
        &mut self,
        root: &Path,
        buffers: &[(PathBuf, Arc<str>)],
        call: ScriptCall<'_>,
        on_warning: &mut dyn FnMut(&str),
        on_start: &mut dyn FnMut(RunSource),
    ) -> Result<RunOutput, OpenError> {
        let warm = self.prepare_until(root, call.cancelled, on_warning)?;
        let loaded = self
            .loaded
            .as_mut()
            .expect("a prepared session holds a workspace");
        if !buffers.is_empty() {
            apply_buffers(loaded, buffers);
        }
        let unsaved_paths: Arc<[PathBuf]> = buffers.iter().map(|(path, _)| path.clone()).collect();
        let settings = CheckSettings {
            project_root: loaded.project_root.clone(),
            config_path: None,
            formats: vlie_sync_dispatch::FormatConfigs::default(),
            jobs: loaded.jobs,
            is_base: false,
            editor: self.editor.clone(),
            unsaved_paths,
        };
        let vfs = Arc::new(loaded.vfs.clone());
        let layout = Arc::new(loaded.layout.clone());
        // A staging script reads its staged edits in this database, so the
        // turns hold it for the run.
        let turns = staging_mode(call.script).is_some().then(|| {
            // A turn's first write would cancel the store's writer.
            loaded.pending_persist.join();
            let config = crate::installed_diagnostics_config(&loaded.db);
            Arc::new(SessionTurns {
                settings: settings.clone(),
                db: Mutex::new(std::mem::replace(&mut loaded.db, VlieDatabase::new())),
                vfs: Arc::clone(&vfs),
                layout: Arc::clone(&layout),
                config,
                created: CreatedFiles::default(),
            })
        });
        let limits = limits_of(&loaded.starlark);
        on_start(if warm {
            RunSource::WarmSession
        } else {
            RunSource::ColdSession
        });
        let mut started = Instant::now();
        let Ok(ScriptRun {
            mut output,
            prepared,
            editor,
        }) = run_on(&settings, limits, call, &mut || {
            started = Instant::now();
            let db = match &turns {
                Some(turns) => turns.db.lock().clone(),
                None => loaded.db.clone(),
            };
            let config = crate::installed_diagnostics_config(&db);
            Ok::<_, Infallible>(Revision {
                db,
                vfs: Arc::clone(&vfs),
                layout: Arc::clone(&layout),
                config,
                editor_snapshot: None,
                turns: turns.clone().map(|turns| turns as Arc<dyn StagedTurns>),
            })
        });
        if let Some(turns) = &turns {
            loaded.db = std::mem::replace(&mut *turns.db.lock(), VlieDatabase::new());
        }
        let budget = (started, limits);
        let cancelled = || call.cancelled.load(Ordering::Acquire);
        // The gate's first write would cancel the store's writer, so each
        // gate waits for it first.
        if let Some(prepared) = prepared {
            finish_staged(
                &settings,
                call.script,
                &mut output,
                Some(prepared),
                call.cancelled,
                |tx| {
                    loaded.pending_persist.join();
                    settings.gate_delta(Gated::of(loaded), tx, budget, cancelled)
                },
            );
        } else if let Some(tx) = transaction_of(&output, call.script) {
            loaded.pending_persist.join();
            let staging = staging_mode(call.script).is_some();
            match settings.gate(Gated::of(loaded), tx, staging, budget, cancelled) {
                Ok(Admitted {
                    prepared: Some(prepared),
                    ..
                }) => conclude(
                    &mut output,
                    call.script,
                    &settings.project_root,
                    (prepared, editor),
                    call.cancelled,
                ),
                Ok(_) => {}
                Err(error) => output.result = Err(error),
            }
        }
        // An attached editor's workspace serves the next call, and unsaved
        // text is no state of the disk.
        if self.editor.is_some() || !buffers.is_empty() {
            self.reset_retained();
        } else {
            crate::sweep_wave(&mut loaded.db);
        }
        Ok(output)
    }

    /// [`prepare`](Self::prepare), given up once `cancelled` is set. Returns
    /// whether the session was warm.
    fn prepare_until(
        &mut self,
        root: &Path,
        cancelled: &AtomicBool,
        on_warning: &mut dyn FnMut(&str),
    ) -> Result<bool, OpenError> {
        let warm = vlie_script::cancellable(cancelled, |stop| {
            self.set_cancellation(Some(Arc::clone(stop)));
            // An interrupted session is reset below, and any other unwind
            // goes on to its owner.
            let prepared = catch_unwind(AssertUnwindSafe(|| {
                stop.scoped(|| {
                    vlie_runtime::cancellation::checkpoint();
                    self.prepare(root, None, None, None, Sources::Project, on_warning)
                        .map(|prepared| prepared.warm)
                })
            }));
            let interrupted = stop.finish();
            self.set_cancellation(None);
            match prepared {
                Err(payload) if !interrupted || !crate::is_interruption(payload.as_ref()) => {
                    resume_unwind(payload)
                }
                Ok(prepared) if !interrupted => prepared.map_err(CheckError::from),
                _ => {
                    // A handle that was cancelled stays so.
                    self.reset_retained();
                    Err(DriverError::Cancelled.into())
                }
            }
        })??;
        Ok(warm)
    }
}

/// Runs a script on the workspace `editor` serves, with its unsaved text or,
/// for [`TextSource::Disk`], without. Each warning goes to `on_warning`, and
/// the state each attempt reads goes to `on_start` once it is taken.
///
/// The first attempt shares the editor's warm analysis, which an edit
/// cancels. The second reads a copy of the state the edit left, so an editor
/// in use delays a run by one attempt at most.
///
/// A transform's semantic gate runs on what the script read: in a write turn
/// of the editor's workspace, or on the copy. A change between the first
/// attempt and its turn restarts the run as an edit during it does.
///
/// # Errors
///
/// Returns an error for which [`OpenError::can_fallback`] holds when the
/// editor's workspace doesn't stand for `root` alone, and otherwise as
/// [`ScriptWorkspace::open`] does.
///
/// [`ScriptWorkspace::open`]: crate::script::ScriptWorkspace::open
pub fn run_script_with_editor(
    editor: &Arc<SessionEndpoint>,
    root: &Path,
    source: TextSource,
    call: ScriptCall<'_>,
    on_warning: &mut dyn FnMut(&str),
    on_start: &mut dyn FnMut(RunSource),
) -> Result<EditorRun, OpenError> {
    let config = vlie_sync_dispatch::load_from(root).map_err(CheckError::from)?;
    let (jobs, _) = vlie_analysis::resolve_jobs(None, config.analysis.jobs);
    let settings = CheckSettings {
        project_root: Vfs::canonical_path(root),
        config_path: None,
        formats: vlie_sync_dispatch::FormatConfigs::default(),
        jobs,
        is_base: false,
        editor: Some(Arc::clone(editor)),
        unsaved_paths: Arc::from([]),
    };
    let limits = limits_of(&config.starlark);
    let config = Arc::new(config);
    let mut isolation = Isolation::Shared;
    let mut unsaved = Vec::new();
    loop {
        let mut read = None;
        let ScriptRun {
            mut output,
            prepared,
            editor: buffers,
        } = run_on(&settings, limits, call, &mut || {
            let snapshot =
                editor_snapshot(editor, root, &config, (source, isolation), call.cancelled)?;
            let config = snapshot
                .db
                .diagnostics_config()
                .ok_or(CheckError::Editor(SessionError::Unavailable))?;
            let source = match isolation {
                Isolation::Shared => {
                    for warning in &snapshot.warnings {
                        on_warning(warning);
                    }
                    RunSource::Editor
                }
                Isolation::Private => RunSource::EditorCopy,
            };
            isolation = Isolation::Private;
            unsaved = snapshot.unsaved;
            on_start(source);
            let vfs = Arc::new(snapshot.vfs);
            let layout = Arc::new(snapshot.layout);
            // A shared snapshot is of the editor's own database, which only
            // its writer can give the staged texts.
            let turns =
                (staging_mode(call.script).is_some() && snapshot.private.is_none()).then(|| {
                    Arc::new(EditorTurns {
                        settings: settings.clone(),
                        editor: Arc::clone(editor),
                        layout: Arc::clone(&layout),
                        revision: snapshot.revision,
                        mark: Mutex::new(snapshot.gate.clone()),
                        created: CreatedFiles::default(),
                    }) as Arc<dyn StagedTurns>
                });
            read = Some(EditorRead {
                started: Instant::now(),
                state: match snapshot.private {
                    Some(private_layout) => EditorState::Copy(Box::new(EditorCopy {
                        db: snapshot.db.clone(),
                        vfs: Arc::clone(&vfs),
                        layout: private_layout,
                        config,
                    })),
                    None => EditorState::Shared(snapshot.revision),
                },
            });
            Ok::<_, OpenError>(Revision {
                db: snapshot.db,
                vfs,
                layout,
                config,
                editor_snapshot: editor.attached_actor().map(|actor| {
                    crate::script::transaction::EditorSnapshot {
                        actor,
                        buffers: snapshot.open_buffers,
                    }
                }),
                turns,
            })
        })?;
        if let Some(read) = read {
            let budget = (read.started, limits);
            let (root, cancelled) = (&settings.project_root, call.cancelled);
            if let Some(prepared) = prepared {
                let mut failed = None;
                finish_staged(
                    &settings,
                    call.script,
                    &mut output,
                    Some(prepared),
                    cancelled,
                    |tx| {
                        let (settings, tx) = (settings.clone(), tx.clone());
                        read.gate(editor, root, cancelled, move |workspace, stopped| {
                            settings.gate_delta(workspace, &tx, budget, stopped)
                        })
                        .unwrap_or_else(|error| {
                            Err(match error {
                                SessionError::RevisionChanged => ScriptError::Conflict,
                                error => {
                                    let raised = ScriptError::Raised(error.to_string());
                                    failed = Some(error);
                                    raised
                                }
                            })
                        })
                    },
                );
                if let Some(error) = failed {
                    return Err(CheckError::Editor(error).into());
                }
            } else if let Some(tx) = transaction_of(&output, call.script) {
                let (settings, tx) = (settings.clone(), tx.clone());
                let staging = staging_mode(call.script).is_some();
                let checked = read.gate(editor, root, cancelled, move |workspace, stopped| {
                    settings.gate(workspace, &tx, staging, budget, stopped)
                });
                match checked {
                    // The write turn is over, so the writer can ask the daemon.
                    Ok(Ok(Admitted {
                        prepared: Some(prepared),
                        ..
                    })) => conclude(
                        &mut output,
                        call.script,
                        root,
                        (prepared, buffers),
                        cancelled,
                    ),
                    Ok(Ok(_)) => {}
                    Ok(Err(error)) => output.result = Err(error),
                    // A staging run never moves on to another revision.
                    Err(SessionError::RevisionChanged) if staging => {
                        output.result = Err(ScriptError::Conflict);
                    }
                    // The next attempt reads a copy, which nothing changes.
                    Err(SessionError::RevisionChanged) => continue,
                    Err(error) => return Err(CheckError::Editor(error).into()),
                }
            }
        }
        return Ok(EditorRun { output, unsaved });
    }
}

/// What the last attempt of a run read, for the gate of its edits.
struct EditorRead {
    started: Instant,
    state: EditorState,
}

enum EditorState {
    /// The editor's own database, at this revision.
    Shared(u64),
    /// A copy, whose only other handle ended with the script.
    Copy(Box<EditorCopy>),
}

struct EditorCopy {
    db: VlieDatabase,
    vfs: Arc<Vfs>,
    layout: SourceLayout,
    config: DiagnosticsConfig,
}

impl EditorRead {
    /// Runs the semantic gate `work` on what the script read: in a write turn
    /// of the editor's workspace, or on the copy. The outer error says why
    /// the editor's workspace gave no turn.
    fn gate<T: Send + 'static>(
        self,
        editor: &SessionEndpoint,
        root: &Path,
        cancelled: &AtomicBool,
        work: impl FnOnce(Gated<'_>, &(dyn Fn() -> bool + Send + Sync)) -> Result<T, ScriptError>
        + Send
        + 'static,
    ) -> Result<Result<T, ScriptError>, SessionError> {
        match self.state {
            EditorState::Copy(mut copy) => {
                let workspace = Gated {
                    db: &mut copy.db,
                    vfs: &copy.vfs,
                    layout: &copy.layout,
                    config: copy.config,
                };
                Ok(work(workspace, &|| cancelled.load(Ordering::Acquire)))
            }
            EditorState::Shared(revision) => {
                let turn = vlie_script::cancellable(cancelled, |stop| {
                    // The turn runs on the editor's thread, so it owns its
                    // inputs, and it ends before this call does.
                    let stopped = Arc::clone(stop);
                    editor.call(root.to_path_buf(), stop, move |state| {
                        state.gate_turn(revision, |workspace| {
                            let workspace = Gated {
                                db: workspace.db,
                                vfs: workspace.vfs,
                                layout: workspace.layout,
                                config: workspace.config,
                            };
                            work(workspace, &|| stopped.is_cancelled())
                        })
                    })
                });
                match turn {
                    Ok(Ok(Err(SessionError::Cancelled)) | Err(SessionError::Cancelled)) => {
                        Ok(Err(ScriptError::Cancelled))
                    }
                    Ok(answer) => answer?,
                    Err(error) => Ok(Err(error)),
                }
            }
        }
    }
}

/// The editor's state once it reflects what is on disk, tried again while the
/// editor changes it. `folder` is the root as the call names it, which
/// `config` was loaded by.
fn editor_snapshot(
    editor: &SessionEndpoint,
    folder: &Path,
    config: &Arc<vlie_sync_dispatch::Config>,
    (source, isolation): (TextSource, Isolation),
    cancelled: &AtomicBool,
) -> Result<CommandSnapshot, OpenError> {
    let root = Vfs::canonical_path(folder);
    loop {
        let snapshot = vlie_script::cancellable(cancelled, |stop| {
            snapshot_result(Some(stop), |_| {
                // Neither turn refreshes or copies a workspace the script
                // can't read.
                let refresh = editor
                    .call(root.clone(), stop, |state| {
                        state.require_single_folder()?;
                        Ok::<_, SessionError>(state.prepare_command_refresh())
                    })??
                    .read();
                // The turn runs on the editor's thread, so it owns its inputs.
                let (folder, config) = (folder.to_path_buf(), Arc::clone(config));
                editor.call(root.clone(), stop, move |state| {
                    state.require_single_folder()?;
                    state.apply_command_refresh(refresh)?;
                    let report = state.validate_command_config(&folder, &config)?;
                    let mut snapshot = state.command_snapshot(source, None, isolation)?;
                    crate::record_extension_report(report, &mut snapshot.warnings, &mut |_| {});
                    Ok::<_, SessionError>(snapshot)
                })?
            })
        })?;
        match snapshot {
            Ok(snapshot) => return Ok(snapshot),
            Err(error) if error.can_retry() => {}
            Err(error) => return Err(CheckError::Editor(error).into()),
        }
    }
}
