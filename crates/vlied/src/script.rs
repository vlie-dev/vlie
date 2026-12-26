// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Scripts over a loaded workspace, for `vlie run`, `vlie eval` and the MCP
//! server's `vlie_eval` (SPC-0330).

mod live;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use rustc_hash::FxHashSet;
use vlie_common::{ContentHash, FileId};
use vlie_project::config::MAX_SCRIPT_TICKS;
use vlie_salsa::{Db as _, VlieDatabase};
use vlie_script::{
    Analysis, Arguments, Attached, Fixes, Invocation, Limits, PackagedScriptInfo, PackagedScripts,
    RunOutput, Script, ScriptError, Snapshot,
};
use vlie_vfs::{ChangeKind, FileDurability, FileLanguage, ValidatedChange, Vfs};
use vlie_workspace::PackagedScript;

use self::live::{LiveWorkspace, Revision};
use crate::{
    CheckError, Loaded, Reporter, compilation_reports_with_class_files, load_until, merge_views,
    output,
};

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

fn trust(root: &Path) -> vlie_workspace::ExtensionTrust {
    vlie_project::is_workspace_trusted(root).into()
}

/// A workspace loaded for scripts, whose source files are followed while
/// they run.
pub struct ScriptWorkspace {
    live: LiveWorkspace,
    limits: Limits,
    check: CheckSettings,
    /// Fills the classpath's cache while a script runs. Dropping it stops.
    _prefetch: Option<vlie_stubs::Prefetch>,
}

/// What a check of the workspace runs with, whatever its state.
#[derive(Clone)]
struct CheckSettings {
    project_root: PathBuf,
    config: vlie_salsa::DiagnosticsConfig,
    jobs: vlie_analysis::Jobs,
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
        let limits = Limits::configured(
            loaded.starlark.script_ticks,
            loaded.starlark.script_heap_mb,
            loaded.starlark.script_deadline_seconds,
        );
        let live = LiveWorkspace::new(
            loaded.db,
            loaded.vfs,
            &loaded.project_root,
            &loaded.source_roots,
            &mut on_warning,
        );
        Ok(ScriptWorkspace {
            live,
            limits,
            check: CheckSettings {
                project_root: loaded.project_root,
                config: loaded.config,
                jobs: loaded.jobs,
            },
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
        let invocation = Invocation {
            script,
            arguments,
            limits: with_ticks(self.limits, ticks),
            attached,
        };
        let scripts = listed(&self.check.project_root);
        vlie_script::run(invocation, cancelled, &mut || {
            let Revision { db, vfs } = self.live.revision();
            Snapshot {
                db,
                root: vlie_common::logical_path(&self.check.project_root),
                analysis: Arc::new(CheckAnalysis {
                    vfs,
                    settings: self.check.clone(),
                    formats: vlie_project::FormatConfigs::default(),
                }),
                scripts: Arc::clone(&scripts),
            }
        })
    }
}

/// Puts each source file of `buffers` in place of its saved text.
fn apply_buffers(loaded: &mut Loaded, buffers: &[(PathBuf, Arc<str>)]) {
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

/// The diagnostics `vlie check` reports, on a script's snapshot.
struct CheckAnalysis {
    /// The files of that snapshot.
    vfs: Arc<Vfs>,
    settings: CheckSettings,
    formats: vlie_project::FormatConfigs,
}

impl Analysis for CheckAnalysis {
    fn checked(&self, db: &VlieDatabase, files: Vec<FileId>) -> Vec<FileId> {
        crate::in_working_set(db, &self.settings.project_root, &files)
    }

    fn diagnostics(
        &self,
        db: &VlieDatabase,
        files: &[FileId],
        fixes: Fixes,
    ) -> Option<Vec<serde_json::Value>> {
        let CheckSettings {
            project_root,
            config,
            jobs,
        } = &self.settings;
        // A script names a file once, and each compilation that reads it has
        // a view of its own.
        let units: Vec<vlie_salsa::SourceFile> = files
            .iter()
            .flat_map(|&file| self.vfs.ids_of(file))
            .filter_map(|id| db.lookup_file(id))
            .collect();
        let schedule = vlie_analysis::Schedule::LongestFirst;
        let reports = vlie_analysis::diagnostics_for(db, &units, &schedule, *jobs).ok()?;
        let reporter = Reporter {
            fixes: fixes == Fixes::Include,
            db,
            vfs: &self.vfs,
            project_root,
            config: *config,
            formats: &self.formats,
        };
        let mut completed = vlie_analysis::CompletedClassFiles::new();
        let mut found = Vec::new();
        for report in &reports {
            completed.record_report(db, report);
            reporter.append(report, &mut found);
        }
        let compilation = compilation_reports_with_class_files(
            db,
            project_root,
            found.iter().map(|(file, d)| (*file, d)),
            *config,
            completed.into_diagnostics(db),
            None,
        );
        let mut found = merge_views(db, &self.vfs, found);
        found.extend(compilation);
        Some(output::json_objects(&found))
    }
}
