// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Scripts over a loaded workspace, for `vlie run`, `vlie eval` and the MCP
//! server's `vlie_eval` (SPC-0330).

mod analysis;
pub(crate) mod live;
pub(crate) mod staged_turns;
mod transaction;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use parking_lot::Mutex;
use rustc_hash::FxHashSet;
use vlie_common::evaluation::EvalMode;
use vlie_common::{ContentHash, FileId};
use vlie_project::config::MAX_SCRIPT_TICKS;
use vlie_salsa::{Db, VlieDatabase};
use vlie_script::{
    Arguments, Attached, DiagnosticsDelta, Invocation, Limits, PackagedScriptInfo, PackagedScripts,
    RunOutput, Script, ScriptError, SemanticGate, Snapshot,
};
use vlie_service::transaction::RefactoringTransaction;
use vlie_vfs::{ChangeKind, FileDurability, FileLanguage, ValidatedChange, Vfs};
use vlie_workspace::PackagedScript;

use self::analysis::CheckAnalysis;
use self::live::{LiveWorkspace, Revision};
pub use self::transaction::evaluation_result;
pub(crate) use self::transaction::{finish_staged, render_introduced_diagnostics};
use crate::{CheckError, Loaded, load_ref_overlay_until, load_until};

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
    let found = vlie_workspace::collect_scripts(root, trust(root));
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
    let mut found = vlie_workspace::collect_scripts(root, trust(root));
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
        vlie_workspace::list_scripts(&root, trust(&root))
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
pub(crate) fn limits_of(starlark: &vlie_project::StarlarkSection) -> Limits {
    Limits::configured(
        starlark.script_ticks,
        starlark.script_heap_mb,
        starlark.script_deadline_seconds,
    )
}

fn trust(root: &Path) -> vlie_workspace::ExtensionTrust {
    vlie_project::is_workspace_trusted(root).into()
}

/// A workspace loaded for scripts, whose source files are followed while
/// they run.
pub struct ScriptWorkspace {
    live: LiveWorkspace,
    limits: Limits,
    check: CheckSettings,
    layout: vlie_workspace::SourceLayout,
    /// Fills the classpath's cache while a script runs. Dropping it stops.
    _prefetch: Option<vlie_stubs::Prefetch>,
}

/// What a check of the workspace runs with, whatever its state.
#[derive(Clone)]
pub(crate) struct CheckSettings {
    pub(crate) project_root: PathBuf,
    pub(crate) config_path: Option<PathBuf>,
    pub(crate) jobs: vlie_analysis::Jobs,
    pub(crate) is_base: bool,
    pub(crate) editor: Option<Arc<vlie_lsp::session::SessionEndpoint>>,
    pub(crate) unsaved_paths: Arc<[PathBuf]>,
}

/// The writable workspace a transform's semantic gate runs on, at the
/// revision the script read.
pub(crate) struct Gated<'a> {
    pub(crate) db: &'a mut VlieDatabase,
    pub(crate) vfs: &'a Vfs,
    pub(crate) layout: &'a vlie_workspace::SourceLayout,
    pub(crate) config: vlie_salsa::DiagnosticsConfig,
}

impl<'a> Gated<'a> {
    /// The workspace a command session retains.
    pub(crate) fn of(loaded: &'a mut Loaded) -> Self {
        Self {
            db: &mut loaded.db,
            vfs: &loaded.vfs,
            layout: &loaded.layout,
            config: loaded.config,
        }
    }
}

/// Whether `script` stages edits, whose gate reports a diagnostics delta.
pub(crate) fn is_staging(script: &Script) -> bool {
    script
        .evaluation()
        .is_some_and(|(mode, _)| mode != EvalMode::ReadOnly)
}

impl CheckSettings {
    /// Computes the diagnostics the edits `tx` add to and remove from
    /// `workspace` (REQ-6221). The workspace is as it was afterwards.
    pub(crate) fn gate_delta(
        &self,
        workspace: Gated<'_>,
        tx: &RefactoringTransaction,
        (started, limits): (Instant, Limits),
        cancelled: impl Fn() -> bool + Send + Sync,
    ) -> Result<DiagnosticsDelta, ScriptError> {
        let Gated {
            db,
            vfs,
            layout,
            config,
        } = workspace;
        let root = &self.project_root;
        SemanticGate {
            root,
            vfs,
            layout,
            config: Some(config),
            jobs: self.jobs,
            deadline: Some((started, limits.deadline)),
        }
        .check_delta(db, tx, cancelled, |db, vfs, introduced| {
            render_introduced_diagnostics(db, vfs, root, introduced)
        })
    }

    /// Admits the edits `tx` of a script that started at `started` and gives
    /// their physical transaction, or refuses them when they add an error to
    /// `workspace` (REQ-0643). The workspace is as it was afterwards.
    pub(crate) fn gate(
        &self,
        workspace: Gated<'_>,
        tx: &RefactoringTransaction,
        (started, limits): (Instant, Limits),
        cancelled: impl Fn() -> bool + Send + Sync,
    ) -> Result<RefactoringTransaction, ScriptError> {
        let Gated {
            db,
            vfs,
            layout,
            config,
        } = workspace;
        SemanticGate {
            root: &self.project_root,
            vfs,
            layout,
            config: Some(config),
            jobs: self.jobs,
            deadline: Some((started, limits.deadline)),
        }
        .validate_for_write(db, tx, cancelled)
    }
}

/// A returned transform edit set, which its semantic gate has yet to admit.
/// Staging modes use their selected verification and `run_on` has already
/// finalized their transaction report.
pub(crate) fn transaction_of<'a>(
    output: &'a RunOutput,
    script: &Script,
) -> Option<&'a RefactoringTransaction> {
    if script
        .evaluation()
        .is_some_and(|(mode, _)| mode != EvalMode::ReadOnly)
    {
        return None;
    }
    output.result.as_ref().ok()?.transaction.as_deref()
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
/// cancels the run. Returns any prepared transaction separately so the caller
/// can run `verify = "no_new_errors"` on an exclusive write turn before
/// previewing or committing.
pub(crate) fn run_on<E>(
    settings: &CheckSettings,
    limits: Limits,
    call: ScriptCall<'_>,
    revisions: &mut dyn FnMut() -> Result<Revision, E>,
) -> Result<(RunOutput, Option<transaction::Prepared>), E> {
    let invocation = Invocation {
        script: call.script,
        arguments: call.arguments,
        limits: with_ticks(limits, call.ticks),
        attached: call.attached,
    };
    let scripts = listed(&settings.project_root);
    let prepared = Arc::new(Mutex::new(None));
    let mut output = vlie_script::try_run(invocation, call.cancelled, &mut || {
        prepared.lock().take();
        let Revision {
            db,
            vfs,
            layout,
            config,
            turns,
        } = revisions()?;
        Ok(Snapshot {
            db,
            root: vlie_common::logical_path(&settings.project_root),
            analysis: Arc::new(CheckAnalysis {
                vfs,
                layout,
                config,
                settings: settings.clone(),
                formats: vlie_project::FormatConfigs::default(),
                prepared: Arc::clone(&prepared),
                turns,
            }),
            scripts: Arc::clone(&scripts),
        })
    })?;
    if call.cancelled.load(Ordering::Acquire) {
        output.result = Err(ScriptError::Cancelled);
        return Ok((output, None));
    }
    let prepared = prepared.lock().take();
    Ok((output, prepared))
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
        let live = LiveWorkspace::new(
            Revision {
                db: loaded.db,
                vfs: Arc::new(loaded.vfs),
                layout: Arc::new(loaded.layout.clone()),
                config: loaded.config,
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
        let live =
            LiveWorkspace::read_only(loaded.db, loaded.vfs, loaded.layout.clone(), loaded.config);
        Ok(ScriptWorkspace {
            live,
            limits,
            check: CheckSettings {
                project_root: loaded.project_root,
                config_path: config_path.map(Path::to_path_buf),
                jobs: loaded.jobs,
                is_base: true,
                editor: None,
                unsaved_paths: Arc::from([]),
            },
            layout: loaded.layout,
            _prefetch: loaded.prefetch,
        })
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
    /// the same revision. Staging evaluations finalize their own report. The callback also receives whether another pass was
    /// requested, and its refusal becomes the script result.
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
            let (mut output, prepared) = match run_on(&self.check, self.limits, call, &mut || {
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
                Ok(result) => result,
                Err(error) => {
                    return RunOutput {
                        log: String::new(),
                        result: Err(error),
                    };
                }
            };
            if is_staging(call.script) {
                finish_staged(&self.check, call.script, &mut output, prepared, |tx| {
                    let Some(expected) = expected.as_ref() else {
                        return Err(ScriptError::Conflict);
                    };
                    self.live
                        .on_revision(expected, |revision| {
                            let workspace = Gated {
                                db: &mut revision.db,
                                vfs: &revision.vfs,
                                layout: &self.layout,
                                config: revision.config,
                            };
                            let budget = (started, self.limits);
                            self.check.gate_delta(workspace, tx, budget, || {
                                cancelled.load(Ordering::Acquire)
                            })
                        })
                        .unwrap_or(Err(ScriptError::Conflict))
                });
                return output;
            }
            let Some(tx) = transaction_of(&output, call.script) else {
                return output;
            };
            let next_pass = output.result.as_ref().is_ok_and(|result| result.next_pass);
            let Some(expected) = expected else {
                return output;
            };
            if let Some(checked) = self.live.on_revision(&expected, |revision| {
                let workspace = Gated {
                    db: &mut revision.db,
                    vfs: &revision.vfs,
                    layout: &self.layout,
                    config: revision.config,
                };
                let budget = (started, self.limits);
                let tx = self
                    .check
                    .gate(workspace, tx, budget, || cancelled.load(Ordering::Acquire))?;
                finish(&revision.db, &revision.vfs, &tx, next_pass)
            }) {
                if let Err(error) = checked {
                    output.result = Err(error);
                }
                return output;
            }
        }
        RunOutput {
            log: String::new(),
            result: Err(ScriptError::ChangedTwice),
        }
    }
}

/// Puts each source file of `buffers` in place of its saved text.
pub(crate) fn apply_buffers(loaded: &mut Loaded, buffers: &[(PathBuf, Arc<str>)]) {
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
                path: vlie_common::logical_path(loaded.vfs.file_path(file)),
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
