// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Scripts over a loaded workspace, for `vlie run`, `vlie eval` and the MCP
//! server's `vlie_eval` (SPC-0330).

pub mod analysis;
pub mod gate;
pub mod live;
pub mod staged_turns;
pub mod transaction;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use parking_lot::Mutex;
use rustc_hash::FxHashSet;
use vlie_core::{ContentHash, FileId};
use vlie_ide_edit::transaction::RefactoringTransaction;
use vlie_runtime::evaluation::EvalMode;
use vlie_salsa::Db;
use vlie_script::{
    Arguments, Attached, Invocation, Limits, PackagedScriptInfo, PackagedScripts, RunOutput,
    Script, ScriptError, Snapshot,
};
use vlie_sync_dispatch::config::MAX_SCRIPT_TICKS;
use vlie_vfs::{ChangeKind, FileDurability, FileLanguage, ValidatedChange, Vfs};
use vlie_workspace_extensions::PackagedScript;

use self::analysis::CheckAnalysis;
use self::gate::{Gated, conclude, staging_mode, transaction_of};
use self::live::{LiveWorkspace, Revision};
pub use self::transaction::evaluation_result;
pub use self::transaction::finish_staged;
use crate::{CheckError, Loaded, load_ref_overlay_until, load_until};

/// Read the script file `path` names from `directory`. One that lies in an
/// untrusted workspace came with it, so it doesn't run (REQ-0792).
///
/// A confined worker resolves no link in the name: it refuses a file it can't
/// open under its workspace grant, and every file it can open there belongs
/// to a workspace it doesn't trust.
///
/// # Errors
/// Returns the reason the script can't be read or must not run.
pub fn read_script_file(root: &Path, path: &Path, directory: &Path) -> Result<Script, String> {
    let unreadable = |e: std::io::Error| format!("can't read the script {}: {e}", path.display());
    let confined = vlie_runtime::filesystem::is_confined();
    let mut file = directory.join(path);
    if confined {
        vlie_runtime::filesystem::open_workspace_read(&file).map_err(unreadable)?;
    } else {
        file = file.canonicalize().map_err(unreadable)?;
    }
    let workspace = root
        .canonicalize()
        .map_err(|e| format!("cannot resolve workspace directory {}: {e}", root.display()))?;
    if (confined || file.starts_with(&workspace)) && !vlie_sync_dispatch::is_workspace_trusted(root)
    {
        return Err(format!(
            "{} is in this workspace, which isn't trusted, so it doesn't run; run 'vlie sync \
             --trust' to trust it",
            path.display()
        ));
    }
    let text = vlie_workspace_extensions::read_source_file(&file)?;
    Ok(Script::text(path.display().to_string(), text))
}

/// Why a packaged script can't be run by its name.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ScriptLookupError {
    /// The workspace brings scripts and the user hasn't trusted it, so
    /// nothing says whether one of them has the name (REQ-0792).
    #[error(
        "script `{0}` isn't bundled, and this workspace isn't trusted, so its own scripts don't \
         run; run 'vlie sync --trust' to trust it"
    )]
    Untrusted(String),
    /// No script has the name.
    #[error("no script is named `{name}`; the scripts are {}", .known.join(", "))]
    Unknown {
        /// The name asked for.
        name: String,
        /// The names there are.
        known: Vec<String>,
    },
}

/// The scripts that run by name in the workspace at `root`, in name order.
///
/// Each extension left out for another reason than trust is delivered to
/// `on_warning`.
pub fn scripts(root: &Path, mut on_warning: impl FnMut(&str)) -> Vec<PackagedScript> {
    let found = vlie_workspace_extensions::collect_scripts(root, trust(root));
    for refused in &found.refused {
        on_warning(&refused.to_string());
    }
    found.scripts.into_values().collect()
}

/// The packaged script `name` calls in the workspace at `root`.
///
/// # Errors
///
/// Returns [`ScriptLookupError::Untrusted`] for a name only a skipped
/// workspace script could have and [`ScriptLookupError::Unknown`] for a name
/// nothing has.
pub fn packaged(
    root: &Path,
    name: &str,
    mut on_warning: impl FnMut(&str),
) -> Result<Script, ScriptLookupError> {
    let mut found = vlie_workspace_extensions::collect_scripts(root, trust(root));
    if let Some(script) = found.scripts.remove(name) {
        let runnable = Script::packaged(name, script.entry, script.manifest.args, script.stability);
        return Ok(match script.manifest.applies_to {
            Some(preconditions) => runnable.with_preconditions(preconditions),
            None => runnable,
        });
    }
    if !found.skipped.is_empty() {
        return Err(ScriptLookupError::Untrusted(name.to_owned()));
    }
    // The name may be one of a script that was refused.
    for refused in &found.refused {
        on_warning(&refused.to_string());
    }
    Err(ScriptLookupError::Unknown {
        name: name.to_owned(),
        known: found.scripts.into_keys().map(String::from).collect(),
    })
}

/// The packaged scripts as `api("scripts")` lists them in the workspace at
/// `root`, in name order.
fn listed(root: &Path) -> PackagedScripts {
    let root = root.to_path_buf();
    vlie_script::packaged_scripts(move || {
        vlie_workspace_extensions::list_scripts(&root, trust(&root))
            .scripts
            .into_values()
            .map(|script| PackagedScriptInfo {
                name: script.manifest.name,
                description: script.manifest.description,
                args: script.manifest.args,
            })
            .collect()
    })
}

/// Runs a script that only explores the API, without syncing, trusting or
/// loading the workspace at `root`. `ticks` replaces the default tick budget,
/// up to the most a file may configure.
///
/// Returns `None` for a script that needs a [`ScriptWorkspace`].
pub fn explore(
    root: &Path,
    script: &Script,
    arguments: Arguments<'_>,
    ticks: Option<u64>,
    attached: Attached,
    cancelled: &AtomicBool,
) -> Option<RunOutput> {
    let limits = Limits::default();
    let invocation = Invocation {
        script,
        arguments,
        limits: with_ticks(limits, ticks),
        attached,
    };
    vlie_script::run_without_workspace(invocation, cancelled, listed(root))
}

fn with_ticks(limits: Limits, ticks: Option<u64>) -> Limits {
    Limits {
        ticks: ticks.map_or(limits.ticks, |ticks| ticks.min(MAX_SCRIPT_TICKS)),
        ..limits
    }
}

/// The limits the `[starlark]` table of a workspace sets.
pub fn limits_of(starlark: &vlie_sync_dispatch::StarlarkSection) -> Limits {
    Limits::configured(
        starlark.script_ticks,
        starlark.script_heap_mb,
        starlark.script_deadline_seconds,
    )
}

fn trust(root: &Path) -> vlie_workspace_extensions::ExtensionTrust {
    vlie_sync_dispatch::is_workspace_trusted(root).into()
}

/// A workspace loaded for scripts, whose source files are followed while
/// they run.
pub struct ScriptWorkspace {
    live: LiveWorkspace,
    limits: Limits,
    check: CheckSettings,
    layout: vlie_workspace::SourceLayout,
    /// Fills the classpath's cache while a script runs. Dropping it stops.
    _prefetch: Option<vlie_library_index::Prefetch>,
}

impl ScriptWorkspace {
    /// The workspace's current read revision.
    pub fn revision(&self) -> Revision {
        self.live.revision()
    }

    /// Command configuration for analysis of this workspace.
    pub fn check_settings(&self) -> &CheckSettings {
        &self.check
    }
}

/// What a check of the workspace runs with, whatever its state.
#[derive(Clone)]
pub struct CheckSettings {
    pub project_root: PathBuf,
    pub config_path: Option<PathBuf>,
    /// Formatted edits and fixes use the same explicit or discovered settings
    /// in base and staged analyses. Clones share parsed format tables.
    pub formats: vlie_sync_dispatch::FormatConfigs,
    pub jobs: vlie_analysis::Jobs,
    pub is_base: bool,
    pub editor: Option<Arc<vlie_lsp_session::session::SessionEndpoint>>,
    pub unsaved_paths: Arc<[PathBuf]>,
}

/// Output of running a script on a workspace snapshot.
pub struct ScriptRun {
    pub output: RunOutput,
    pub prepared: Option<transaction::Prepared>,
    pub trial: Option<vlie_script::StagedTrial>,
    pub editor: Option<transaction::EditorSnapshot>,
}
/// One call of a script over a workspace.
#[derive(Copy, Clone, Debug)]
pub struct ScriptCall<'a> {
    /// The script.
    pub script: &'a Script,
    /// The values for the arguments it declares.
    pub arguments: Arguments<'a>,
    /// The tick budget in place of the configured one, up to the most a file
    /// may configure.
    pub ticks: Option<u64>,
    /// What the caller reads next to the result's text.
    pub attached: Attached,
    /// Set by the caller to end the call.
    pub cancelled: &'a AtomicBool,
}

/// Runs `call` on a state from `revisions`, and on another when a write
/// cancels the run. Returns any prepared transaction and, where a commit can
/// reach attached editors, their buffers as the last attempt read them.
pub fn run_on<E>(
    settings: &CheckSettings,
    limits: Limits,
    call: ScriptCall<'_>,
    revisions: &mut dyn FnMut() -> Result<Revision, E>,
) -> Result<ScriptRun, E> {
    let invocation = Invocation {
        script: call.script,
        arguments: call.arguments,
        limits: with_ticks(limits, call.ticks),
        attached: call.attached,
    };
    let scripts = listed(&settings.project_root);
    let prepared = Arc::new(Mutex::new(None));
    let trial = Arc::new(Mutex::new(None));
    let mut editor = None;
    let mut output = vlie_script::try_run(invocation, call.cancelled, &mut || {
        prepared.lock().take();
        trial.lock().take();
        let Revision {
            db,
            vfs,
            layout,
            config,
            editor_snapshot,
            turns,
        } = revisions()?;
        let editor_snapshot = editor_snapshot.or_else(|| {
            if !call
                .script
                .evaluation()
                .is_some_and(|(mode, _)| mode == EvalMode::Commit)
            {
                return None;
            }
            let actor = settings.editor.as_ref()?.attached_actor()?;
            let buffers = actor.open_buffers();
            Some(transaction::EditorSnapshot { actor, buffers })
        });
        editor.clone_from(&editor_snapshot);
        Ok(Snapshot {
            db,
            root: vlie_core::logical_path(&settings.project_root),
            analysis: Arc::new(CheckAnalysis {
                vfs,
                layout,
                config,
                settings: settings.clone(),
                prepared: Arc::clone(&prepared),
                trial: Arc::clone(&trial),
                overlay_layer: Mutex::new(None),
                editor_snapshot,
                turns,
            }),
            scripts: Arc::clone(&scripts),
        })
    })?;
    if call.cancelled.load(Ordering::Acquire) {
        output.result = Err(ScriptError::Cancelled);
        return Ok(ScriptRun {
            output,
            prepared: None,
            trial: None,
            editor: None,
        });
    }
    let prepared = prepared.lock().take();
    let trial = trial.lock().take();
    Ok(ScriptRun {
        output,
        prepared,
        trial,
        editor,
    })
}

impl ScriptWorkspace {
    /// Loads the workspace at `root` as `vlie check` does, until `cancelled`
    /// is set. Each file of `buffers` has that text in place of what is on
    /// disk, and one that isn't saved yet joins the workspace as a saved file
    /// would. Each warning goes to `on_warning`.
    ///
    /// # Errors
    ///
    /// Returns [`OpenError::Load`] for a `.vlie.toml` that can't be read or
    /// parsed and for a cancelled load, and [`OpenError::Script`] when the
    /// thread that watches `cancelled` doesn't start.
    pub fn open(
        root: &Path,
        config_path: Option<&Path>,
        buffers: &[(PathBuf, Arc<str>)],
        cancelled: &AtomicBool,
        mut on_warning: impl FnMut(&str),
    ) -> Result<ScriptWorkspace, OpenError> {
        let mut loaded = vlie_script::cancellable(cancelled, |call| {
            load_until(call, root, config_path, &mut on_warning)
        })??;
        apply_buffers(&mut loaded, buffers);
        let limits = limits_of(&loaded.starlark);
        let config = crate::installed_diagnostics_config(&loaded.db);
        let live = LiveWorkspace::new(
            Revision {
                db: loaded.db,
                vfs: Arc::new(loaded.vfs),
                layout: Arc::new(loaded.layout.clone()),
                config,
                editor_snapshot: None,
                turns: None,
            },
            &loaded.project_root,
            &loaded.source_roots,
            &mut on_warning,
        );
        let unsaved_paths: Arc<[PathBuf]> = buffers.iter().map(|(path, _)| path.clone()).collect();
        Ok(ScriptWorkspace {
            live,
            limits,
            check: CheckSettings {
                project_root: loaded.project_root,
                config_path: config_path.map(Path::to_path_buf),
                formats: vlie_sync_dispatch::FormatConfigs::new(config_path)
                    .map_err(CheckError::from)?,
                jobs: loaded.jobs,
                is_base: false,
                editor: None,
                unsaved_paths,
            },
            layout: loaded.layout,
            _prefetch: loaded.prefetch,
        })
    }

    /// Loads a static read-only Git ref overlay at `reference` for scripts
    /// (`vlie run --base`, `vlie eval --base`, and MCP `vlie_eval` with `base`),
    /// without mutating the working tree, editor overlays, or persistent store.
    ///
    /// # Errors
    ///
    /// Returns [`OpenError::Load`] for a Git refusal/failure, configuration
    /// error, or cancelled load, and [`OpenError::Script`] when the
    /// cancellation watcher cannot start.
    pub fn open_base(
        root: &Path,
        config_path: Option<&Path>,
        reference: &str,
        cancelled: &AtomicBool,
        mut on_warning: impl FnMut(&str),
    ) -> Result<ScriptWorkspace, OpenError> {
        let loaded = vlie_script::cancellable(cancelled, |call| {
            load_ref_overlay_until(call, root, config_path, reference, &mut on_warning)
        })??;
        let limits = Limits::configured(
            loaded.starlark.script_ticks,
            loaded.starlark.script_heap_mb,
            loaded.starlark.script_deadline_seconds,
        );
        let config = crate::installed_diagnostics_config(&loaded.db);
        let live = LiveWorkspace::read_only(loaded.db, loaded.vfs, loaded.layout.clone(), config);
        Ok(ScriptWorkspace {
            live,
            limits,
            check: CheckSettings {
                project_root: loaded.project_root,
                config_path: config_path.map(Path::to_path_buf),
                formats: vlie_sync_dispatch::FormatConfigs::new(config_path)
                    .map_err(CheckError::from)?,
                jobs: loaded.jobs,
                is_base: true,
                editor: None,
                unsaved_paths: Arc::from([]),
            },
            layout: loaded.layout,
            _prefetch: loaded.prefetch,
        })
    }

    /// Attach the editor endpoint to an independently loaded revision so
    /// commits still route edits for its open buffers through the connection.
    pub fn with_editor(mut self, editor: Arc<vlie_lsp_session::session::SessionEndpoint>) -> Self {
        self.check.editor = Some(editor);
        self
    }

    /// Runs `script` until it ends or `cancelled` is set. `ticks` replaces
    /// the configured tick budget, up to the most a file may configure.
    pub fn run(
        &self,
        script: &Script,
        arguments: Arguments<'_>,
        ticks: Option<u64>,
        attached: Attached,
        cancelled: &AtomicBool,
    ) -> RunOutput {
        let call = ScriptCall {
            script,
            arguments,
            ticks,
            attached,
            cancelled,
        };
        self.run_with_transaction(call, |_, _, _, _| Ok(()))
    }

    /// Run a script and consume its validated returned transform transaction on
    /// the same revision. The callback also receives whether another pass was
    /// requested, and its refusal becomes the script result.
    ///
    /// A staging evaluation reports its own transaction and never calls
    /// `finish`. A transform's passes the same semantic gate first.
    pub fn run_with_transaction(
        &self,
        call: ScriptCall<'_>,
        mut finish: impl FnMut(&dyn Db, &Vfs, &RefactoringTransaction, bool) -> Result<(), ScriptError>,
    ) -> RunOutput {
        let cancelled = call.cancelled;
        // The evaluator reads snapshots. Only after it has released those
        // handles can the owner test the merged transaction in a write turn.
        let mut attempts = 0;
        while attempts < 2 {
            let mut expected = None;
            let mut started = Instant::now();
            let ScriptRun {
                mut output,
                prepared,
                trial,
                editor,
            } = match run_on(&self.check, self.limits, call, &mut || {
                // A race at the write turn spends the same one-retry budget
                // as a revision change during evaluation.
                if attempts == 2 {
                    return Err(ScriptError::ChangedTwice);
                }
                attempts += 1;
                let revision = self.live.revision();
                started = Instant::now();
                expected = Some(Arc::clone(&revision.vfs));
                Ok(revision)
            }) {
                Ok(ran) => ran,
                Err(error) => {
                    return RunOutput {
                        log: String::new(),
                        result: Err(error),
                    };
                }
            };
            if let Some(prepared) = prepared {
                finish_staged(
                    &self.check,
                    call.script,
                    &mut output,
                    Some(prepared),
                    cancelled,
                    |tx| {
                        let Some(expected) = expected.as_ref() else {
                            return Err(ScriptError::Conflict);
                        };
                        self.live
                            .on_revision(expected, |revision| {
                                let workspace = Gated {
                                    db: &revision.db,
                                    vfs: &revision.vfs,
                                    layout: &self.layout,
                                };
                                let budget = (started, self.limits);
                                self.check.gate_delta(&workspace, tx, trial, budget, || {
                                    cancelled.load(Ordering::Acquire)
                                })
                            })
                            .unwrap_or(Err(ScriptError::Conflict))
                    },
                );
                return output;
            }
            let Some(tx) = transaction_of(&output, call.script) else {
                return output;
            };
            let next_pass = output.result.as_ref().is_ok_and(|result| result.next_pass);
            let Some(expected) = expected else {
                return output;
            };
            let staging = staging_mode(call.script).is_some();
            let checked = self.live.on_revision(&expected, |revision| {
                let workspace = Gated {
                    db: &revision.db,
                    vfs: &revision.vfs,
                    layout: &self.layout,
                };
                let budget = (started, self.limits);
                let stop = || cancelled.load(Ordering::Acquire);
                let admitted = self
                    .check
                    .gate(&workspace, tx, trial, staging, budget, stop)?;
                if admitted.prepared.is_none() {
                    finish(&revision.db, &revision.vfs, &admitted.tx, next_pass)?;
                }
                Ok(admitted.prepared)
            });
            match checked {
                Some(Ok(Some(prepared))) => conclude(
                    &mut output,
                    call.script,
                    &self.check.project_root,
                    (prepared, editor),
                    cancelled,
                ),
                Some(Ok(None)) => {}
                Some(Err(error)) => output.result = Err(error),
                // A staging run never moves on to another revision.
                None if staging => output.result = Err(ScriptError::Conflict),
                None => continue,
            }
            return output;
        }
        RunOutput {
            log: String::new(),
            result: Err(ScriptError::ChangedTwice),
        }
    }
}

/// Puts each source file of `buffers` in place of its saved text.
pub fn apply_buffers(loaded: &mut Loaded, buffers: &[(PathBuf, Arc<str>)]) {
    let members: FxHashSet<FileId> = loaded
        .db
        .workspace()
        .map(|workspace| workspace.files(&loaded.db).iter().copied().collect())
        .unwrap_or_default();
    let changes = buffers
        .iter()
        .filter_map(|(path, text)| {
            let language = FileLanguage::from_path(path);
            if !matches!(
                language,
                FileLanguage::Java | FileLanguage::Kotlin | FileLanguage::KotlinScript
            ) {
                return None;
            }
            let file = loaded.vfs.intern_file(path, language);
            loaded.vfs.set_overlay(file, Arc::clone(text));
            Some(ValidatedChange {
                file,
                new_content: Arc::clone(text),
                new_hash: ContentHash::of(text),
                kind: if members.contains(&file) {
                    ChangeKind::Modified
                } else {
                    ChangeKind::Created
                },
                language,
                path: vlie_core::logical_path(loaded.vfs.file_path(file)),
                durability: FileDurability::Low,
                undecodable: None,
            })
        })
        .collect();
    vlie_workspace::apply_validated_changes(
        &mut loaded.db,
        &mut loaded.vfs,
        &loaded.layout,
        changes,
    );
}

/// Why a workspace can't be loaded for a script.
#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    /// The load failed as `vlie check`'s does.
    #[error(transparent)]
    Load(#[from] CheckError),
    /// The load couldn't be watched for a cancellation.
    #[error(transparent)]
    Script(#[from] ScriptError),
}

impl OpenError {
    /// Whether an editor's workspace can't serve the call, which can then
    /// load a state of its own.
    pub fn can_fallback(&self) -> bool {
        matches!(self, Self::Load(CheckError::Editor(error)) if error.can_fallback())
    }
}
