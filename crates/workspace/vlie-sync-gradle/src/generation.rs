// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Gradle source-generation (`vlieGenerate`) driver, per-compilation failure
//! attribution, native protoc-plugin skip retention, and recovery persistence.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Serialize};
use vlie_core::{ProcessOutput, ProcessRunner};

use super::invocation::{invoke_gradle, missing_protoc_plugins, prefixed_lines};
use vlie_sync_core::capture::CaptureKit;
use vlie_sync_core::config::{FailedBuild, ProjectConfig};
use vlie_sync_core::options::{SyncError, SyncOptions};
use vlie_sync_core::raw_files::{clear_generation_state, state_path_for};

#[path = "generation_tasks.rs"]
pub mod tasks;

use tasks::collect_failed_generator_tasks;

/// The most unplannable producer tasks a sync invocation leaves out.
pub(super) const MAX_EXCLUDED_TASKS: usize = 16;

/// Persistent record of source-generation failures or skipped native codegen
/// plugins for one Gradle model extraction, stored beside `sync-output.json`
/// so interrupted sync recovery never drops generator attribution.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GenerationOutcome {
    /// Whether source generation failed globally (invocation error, root
    /// `:vlieGenerate` planning failure, or non-zero exit with no attributable
    /// task or source set).
    #[serde(default)]
    pub all_failed: bool,
    /// Modules whose generators failed without a specific source-set owner.
    #[serde(default)]
    pub failed_modules: Vec<String>,
    /// Specific `(module, source_set)` pairs whose generators failed, could
    /// not be planned or created, or skipped a missing native codegen plugin.
    #[serde(default)]
    pub failed_compilations: Vec<(String, String)>,
    /// Concise human-readable lines describing what generation left out,
    /// recorded in the root `FailedBuild` entry so the model is never reported
    /// or cached as complete.
    #[serde(default)]
    pub reasons: Vec<String>,
}

impl GenerationOutcome {
    pub fn is_empty(&self) -> bool {
        !self.all_failed
            && self.failed_modules.is_empty()
            && self.failed_compilations.is_empty()
            && self.reasons.is_empty()
    }

    pub(super) fn record_module(&mut self, module: String) {
        if !self.failed_modules.contains(&module) {
            self.failed_modules.push(module);
        }
    }

    pub fn record_compilation(&mut self, module: String, source_set: String) {
        let pair = (module, source_set);
        if !self.failed_compilations.contains(&pair) {
            self.failed_compilations.push(pair);
        }
    }

    pub fn record_reason(&mut self, reason: String) {
        if !reason.is_empty() && !self.reasons.contains(&reason) {
            self.reasons.push(reason);
        }
    }

    pub(super) fn has_attribution(&self) -> bool {
        self.all_failed || !self.failed_modules.is_empty() || !self.failed_compilations.is_empty()
    }

    pub(super) fn merge_from(&mut self, other: &Self) {
        self.all_failed |= other.all_failed;
        for module in &other.failed_modules {
            self.record_module(module.clone());
        }
        for (module, ss) in &other.failed_compilations {
            self.record_compilation(module.clone(), ss.clone());
        }
        for reason in &other.reasons {
            self.record_reason(reason.clone());
        }
    }
}

/// Generation state threaded across retries inside one `run_model` call.
#[derive(Default)]
pub struct GenerationState {
    pub(super) reported: FxHashSet<String>,
    pub(super) skipped_native: GenerationOutcome,
    pub outcome: GenerationOutcome,
    /// What the capture directory held before the first run: a build
    /// captures beside the builds it is nested with, but over its own
    /// earlier runs, because each run compiles everything again.
    captured_before: FxHashSet<OsString>,
}

impl GenerationState {
    pub(super) fn of(options: &SyncOptions) -> Self {
        Self {
            captured_before: options
                .capture
                .as_ref()
                .map(CaptureKit::held)
                .unwrap_or_default(),
            ..Self::default()
        }
    }

    /// Reset per-attempt failures before a model retry while preserving
    /// skipped native-codegen attributions when `-PvlieSkipNativeCodegen=true`
    /// remains active in `model_args`.
    pub(super) fn reset_for_retry(&mut self, model_args: &[PathBuf]) {
        self.outcome = GenerationOutcome::default();
        if has_skip_native_codegen(model_args) {
            self.outcome.merge_from(&self.skipped_native);
        } else {
            self.skipped_native = GenerationOutcome::default();
        }
    }
}

fn has_skip_native_codegen(args: &[PathBuf]) -> bool {
    args.iter()
        .any(|arg| arg.as_os_str() == "-PvlieSkipNativeCodegen=true")
}

/// Persist `outcome` beside `output_path` before the model run starts,
/// so interrupted recovery restores its source-generation attribution.
///
/// # Errors
/// Returns a sync error when the sidecar cannot be replaced or removed.
pub fn save_outcome(output_path: &Path, outcome: &GenerationOutcome) -> Result<(), SyncError> {
    let path = state_path_for(output_path);
    if outcome.is_empty() {
        return clear_generation_state(output_path);
    }
    vlie_runtime::fs::write_atomic(&path, |file| {
        serde_json::to_writer(file, outcome).map_err(|error| {
            SyncError::WriteError(format!("writing source generation state: {error}"))
        })
    })
}

/// Load a persisted generation outcome. A missing sidecar also represents
/// a successful generation run; a malformed sidecar cannot establish that.
///
/// # Errors
/// Returns a sync error when the sidecar cannot be read or decoded.
pub fn load_outcome(output_path: &Path) -> Result<GenerationOutcome, SyncError> {
    let path = state_path_for(output_path);
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(GenerationOutcome::default());
        }
        Err(error) => return Err(error.into()),
    };
    serde_json::from_reader(std::io::BufReader::new(file)).map_err(|error| {
        if error.is_io() {
            SyncError::IoError(error.into())
        } else {
            SyncError::ParseError(format!("reading source generation state: {error}"))
        }
    })
}

/// Returns `true` when every failed task in `output` was a user-source Java or
/// Kotlin compilation error (with no non-compile producer, generator, or
/// non-task build failures).
pub fn is_only_user_compile_failure(output: &ProcessOutput) -> bool {
    let stderr = String::from_utf8_lossy(&output.stderr);
    if non_compile_failures(&stderr).reported {
        return false;
    }
    let mut outcome = GenerationOutcome::default();
    let summary = collect_failed_generator_tasks(
        output,
        &FxHashMap::default(),
        &FxHashMap::default(),
        &mut outcome,
    );
    summary.generator_failures == 0 && summary.ignored_compile_failures > 0
}

#[derive(Default)]
struct NonCompileFailures {
    reported: bool,
    global: bool,
}

fn non_compile_failures(stderr: &str) -> NonCompileFailures {
    // A planning failure names its task even when no task executed. Other
    // failed build blocks have no task owner, so they affect the build globally.
    let mut failures = NonCompileFailures::default();
    let mut lines = stderr.lines();
    while let Some(line) = lines.next() {
        if line.trim().starts_with("* What went wrong:") {
            let first_problem = lines.by_ref().map(str::trim).find(|l| !l.is_empty());
            if let Some(problem) = first_problem
                && !problem.starts_with("Execution failed for task '")
            {
                failures.reported = true;
                failures.global |= unplannable_task_path(problem).is_none();
            }
        }
    }
    failures
}

struct GenerationContext<'a> {
    gradle: &'a Path,
    root: &'a Path,
    java_home: &'a str,
    options: &'a SyncOptions,
    runner: &'a dyn ProcessRunner,
}

#[derive(Default)]
struct TaskGraphMetadata {
    owners: FxHashMap<String, Vec<(String, String)>>,
    deps: FxHashMap<String, Vec<String>>,
}

/// Runs `vlieGenerate` before `vlieProjectModel` so generated sources exist on
/// disk when the model is extracted, attributing every failed, unplannable, or
/// skipped generator to its owning compilation(s).
///
/// # Errors
///
/// An error that [`SyncError::ends_sync`], which no later run would avoid.
pub fn run_generation(
    gradle: &Path,
    model_args: &mut Vec<PathBuf>,
    root: &Path,
    java_home: &str,
    options: &SyncOptions,
    state: &mut GenerationState,
    runner: &dyn ProcessRunner,
) -> Result<Option<ProcessOutput>, SyncError> {
    let ctx = GenerationContext {
        gradle,
        root,
        java_home,
        options,
        runner,
    };
    let mut args: Vec<PathBuf> = model_args
        .iter()
        .filter(|a| !matches!(a.to_str(), Some("vliePrepareClasspath" | "--continue")))
        .map(|a| {
            if a.as_os_str() == "vlieProjectModel" {
                PathBuf::from("vlieGenerate")
            } else {
                a.clone()
            }
        })
        .chain(std::iter::once(PathBuf::from("--continue")))
        .collect();
    let mut graph = TaskGraphMetadata::default();
    match plan_generation(&ctx, &mut args, &mut graph, state) {
        Ok(output) => {
            if !output.success {
                let stderr = String::from_utf8_lossy(&output.stderr);
                let missing = missing_protoc_plugins(&stderr);
                if !missing.is_empty() && !has_skip_native_codegen(model_args) {
                    record_missing_protoc_plugins(
                        &missing,
                        &graph.owners,
                        &mut state.skipped_native,
                    );
                    options.report_warn(&format!(
                        "Warning: protoc plugins whose executable is missing ({}); \
                         generating without them.",
                        missing.join("; ")
                    ));
                    let mut fallback = args.clone();
                    fallback.push(PathBuf::from("-PvlieSkipNativeCodegen=true"));
                    match plan_generation(&ctx, &mut fallback, &mut graph, state) {
                        Ok(retry) if retry.success => {
                            model_args.push(PathBuf::from("-PvlieSkipNativeCodegen=true"));
                            state.outcome.merge_from(&state.skipped_native);
                            return Ok(Some(retry));
                        }
                        Err(e) if e.ends_sync() => return Err(e),
                        Ok(retry) => {
                            state.outcome.merge_from(&state.skipped_native);
                            let retry_summary = collect_failed_generator_tasks(
                                &retry,
                                &graph.owners,
                                &graph.deps,
                                &mut state.outcome,
                            );
                            let report =
                                non_compile_failures(&String::from_utf8_lossy(&retry.stderr));
                            if report.global {
                                state.outcome.all_failed = true;
                            }
                            if !report.reported
                                && retry_summary.generator_failures == 0
                                && retry_summary.ignored_compile_failures > 0
                            {
                                model_args.push(PathBuf::from("-PvlieSkipNativeCodegen=true"));
                                return Ok(Some(retry));
                            }
                        }
                        Err(e) => {
                            state.outcome.merge_from(&state.skipped_native);
                            state.outcome.all_failed = true;
                            state
                                .outcome
                                .record_reason(format!("source generation retry failed: {e}"));
                        }
                    }
                }
                let before = state.outcome.has_attribution();
                let summary = collect_failed_generator_tasks(
                    &output,
                    &graph.owners,
                    &graph.deps,
                    &mut state.outcome,
                );
                let report = non_compile_failures(&stderr);
                let only_user_compile_errors = !before
                    && !report.reported
                    && summary.generator_failures == 0
                    && summary.ignored_compile_failures > 0;
                if !only_user_compile_errors {
                    if report.global || (!state.outcome.has_attribution() && !before) {
                        state.outcome.all_failed = true;
                    }
                    state.outcome.record_reason(
                        "some of the build's source generators failed; their output is missing"
                            .to_owned(),
                    );
                    options.report_warn(
                        "Warning: some of the build's source generators failed; their output is \
                         missing from the model.",
                    );
                }
            }
            if has_skip_native_codegen(model_args) {
                state.outcome.merge_from(&state.skipped_native);
            }
            Ok(Some(output))
        }
        Err(e) if e.ends_sync() => Err(e),
        Err(e) => {
            state.outcome.all_failed = true;
            state
                .outcome
                .record_reason(format!("source generators did not run: {e}"));
            options.report_warn(&format!(
                "Warning: the build's source generators did not run: {e}"
            ));
            Ok(None)
        }
    }
}

/// Runs `vlieGenerate`, leaving out each task Gradle cannot plan.
fn plan_generation(
    ctx: &GenerationContext<'_>,
    args: &mut Vec<PathBuf>,
    graph: &mut TaskGraphMetadata,
    state: &mut GenerationState,
) -> Result<ProcessOutput, SyncError> {
    let mut excluded = args
        .windows(2)
        .filter(|pair| pair[0].as_os_str() == "--exclude-task")
        .count();
    loop {
        if let Some(kit) = &ctx.options.capture {
            kit.rewind(&state.captured_before);
        }
        let output = invoke_gradle(
            ctx.gradle,
            args,
            ctx.root,
            ctx.java_home,
            ctx.options,
            ctx.runner,
        )?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        collect_task_owners(&stderr, &mut graph.owners);
        collect_generator_deps(&stderr, &mut graph.deps);
        collect_skipped_generators(
            &stderr,
            &graph.owners,
            &mut state.outcome,
            &mut state.skipped_native,
        );
        for warning in prefixed_lines(&stderr, "vlie-generator-warning: ") {
            record_generator_warning(warning, &graph.owners, &mut state.outcome);
            report_once(warning, &mut state.reported, ctx.options);
        }
        if output.success {
            return Ok(output);
        }
        if let Some(vlie_gen) = unplannable_vlie_generate(&stderr) {
            record_vlie_generate_failure(vlie_gen, &mut state.outcome);
            return Ok(output);
        }
        let Some((task, cause)) = unplannable_task(&stderr) else {
            return Ok(output);
        };
        attribute_task_failure(task, &graph.owners, &mut state.outcome);
        let at_limit = excluded >= MAX_EXCLUDED_TASKS;
        let reason = if at_limit {
            format!(
                "source generation task {task} cannot be planned after {excluded} exclusions: {cause}"
            )
        } else {
            format!("source generation left out task {task}, which cannot be planned: {cause}")
        };
        state.outcome.record_reason(reason.clone());
        report_once(&reason, &mut state.reported, ctx.options);
        if at_limit
            || args
                .windows(2)
                .any(|pair| pair[0].as_os_str() == "--exclude-task" && pair[1].as_os_str() == task)
        {
            return Ok(output);
        }
        args.push(PathBuf::from("--exclude-task"));
        args.push(PathBuf::from(task));
        excluded += 1;
    }
}

fn collect_task_owners(stderr: &str, owners: &mut FxHashMap<String, Vec<(String, String)>>) {
    for line in prefixed_lines(stderr, "vlie-generator-owner: ") {
        let mut parts = line.split_whitespace();
        let (Some(task), Some(module), Some(source_set), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        if gradle_task_module(task).is_none() || !absolute_gradle_path(module) {
            continue;
        }
        let entry = owners.entry(task.to_owned()).or_default();
        let pair = (module.to_owned(), source_set.to_owned());
        if !entry.contains(&pair) {
            entry.push(pair);
        }
    }
}

/// Record dependencies reported by Gradle's generator discovery phase.
pub fn collect_generator_deps(stderr: &str, deps: &mut FxHashMap<String, Vec<String>>) {
    for line in prefixed_lines(stderr, "vlie-generator-dep: ") {
        let mut parts = line.split_whitespace();
        let (Some(owner), Some(dep), None) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        if gradle_task_module(owner).is_none() || gradle_task_module(dep).is_none() {
            continue;
        }
        let entry = deps.entry(dep.to_owned()).or_default();
        if !entry.iter().any(|existing| existing == owner) {
            entry.push(owner.to_owned());
        }
    }
}

fn collect_skipped_generators(
    stderr: &str,
    task_owners: &FxHashMap<String, Vec<(String, String)>>,
    outcome: &mut GenerationOutcome,
    skipped_native: &mut GenerationOutcome,
) {
    for line in prefixed_lines(stderr, "vlie-generator-skipped: ") {
        let mut parts = line.split_whitespace();
        let Some(task) = parts.next() else {
            continue;
        };
        let source_set = parts.next().filter(|s| *s != "*");
        let reason = format!("skipped missing native codegen plugin(s) for {task}");
        for target in [&mut *outcome, &mut *skipped_native] {
            if let Some(ss) = source_set
                && let Some(module) = gradle_task_module(task)
            {
                target.record_compilation(module.to_owned(), ss.to_owned());
            } else {
                attribute_task_failure(task, task_owners, target);
            }
            target.record_reason(reason.clone());
        }
    }
}

fn record_missing_protoc_plugins(
    missing: &[&str],
    task_owners: &FxHashMap<String, Vec<(String, String)>>,
    skipped_native: &mut GenerationOutcome,
) {
    for entry in missing {
        let Some(task) = entry.split_whitespace().next() else {
            continue;
        };
        if let Some(owners) = task_owners.get(task) {
            for (module, ss) in owners {
                skipped_native.record_compilation(module.clone(), ss.clone());
            }
        } else if let Some((module, ss)) = infer_proto_task_owner(task) {
            skipped_native.record_compilation(module, ss);
        } else if let Some(module) = gradle_task_module(task) {
            skipped_native.record_module(module.to_owned());
        } else {
            skipped_native.all_failed = true;
        }
        skipped_native.record_reason(format!("skipped missing protoc plugin(s): {entry}"));
    }
}

fn infer_proto_task_owner(task: &str) -> Option<(String, String)> {
    let module = gradle_task_module(task)?;
    let (_, task_name) = task.rsplit_once(':')?;
    let middle = task_name.strip_prefix("generate")?.strip_suffix("Proto")?;
    let ss = if middle.is_empty() {
        "main".to_owned()
    } else {
        let mut chars = middle.chars();
        let first = chars.next()?.to_lowercase().to_string();
        format!("{first}{}", chars.as_str())
    };
    Some((module.to_owned(), ss))
}

fn attribute_task_failure(
    task: &str,
    task_owners: &FxHashMap<String, Vec<(String, String)>>,
    outcome: &mut GenerationOutcome,
) {
    if let Some(owners) = task_owners.get(task)
        && !owners.is_empty()
    {
        for (module, ss) in owners {
            outcome.record_compilation(module.clone(), ss.clone());
        }
        return;
    }
    if let Some(module) = gradle_task_module(task) {
        outcome.record_module(module.to_owned());
    } else {
        outcome.all_failed = true;
    }
}

fn record_vlie_generate_failure(task: &str, outcome: &mut GenerationOutcome) {
    match gradle_task_module(task) {
        Some(module) if module != ":" => outcome.record_module(module.to_owned()),
        _ => outcome.all_failed = true,
    }
    outcome.record_reason(format!("source generation task {task} failed"));
}

fn absolute_gradle_path(path: &str) -> bool {
    path == ":"
        || path
            .strip_prefix(':')
            .is_some_and(|path| path.split(':').all(|part| !part.is_empty()))
}

fn gradle_task_module(task: &str) -> Option<&str> {
    if task == ":" || !absolute_gradle_path(task) {
        return None;
    }
    let (prefix, _) = task.rsplit_once(':')?;
    Some(if prefix.is_empty() { ":" } else { prefix })
}

fn record_generator_warning(
    warning: &str,
    task_owners: &FxHashMap<String, Vec<(String, String)>>,
    outcome: &mut GenerationOutcome,
) {
    if let Some(rest) = warning.strip_prefix("source generator ") {
        if let Some((task, _)) = rest.split_once(" cannot be created") {
            attribute_task_failure(task, task_owners, outcome);
            outcome.record_reason(warning.to_owned());
            return;
        }
        if let Some(rest) = rest.strip_prefix("of the ")
            && let Some((ss, after)) = rest.split_once(" source set in ")
            && let Some((proj, _)) = after.split_once(" cannot be resolved")
        {
            outcome.record_compilation(proj.to_owned(), ss.to_owned());
            outcome.record_reason(warning.to_owned());
            return;
        }
    }
    if let Some(rest) = warning.strip_prefix("prerequisites of the ")
        && let Some((ss, after)) = rest.split_once(" source set's Java compile task in ")
        && let Some((proj, _)) = after.split_once(" cannot be resolved")
    {
        outcome.record_compilation(proj.to_owned(), ss.to_owned());
        outcome.record_reason(warning.to_owned());
    }
}

/// Apply `outcome` to `config`: mark affected compilations
/// `generated_sources_incomplete` and record a root `FailedBuild` summary so
/// the model is never reported or cached as complete (REQ-8698).
pub fn apply_generation_outcome(config: &mut ProjectConfig, outcome: &GenerationOutcome) {
    if outcome.is_empty() {
        return;
    }
    if outcome.all_failed {
        for module in &mut config.modules {
            for compilation in &mut module.compilations {
                compilation.generated_sources_incomplete = true;
            }
        }
    } else {
        let failed_mods: FxHashSet<&str> =
            outcome.failed_modules.iter().map(String::as_str).collect();
        let mut failed_comps: FxHashMap<&str, FxHashSet<&str>> = FxHashMap::default();
        for (mod_id, ss) in &outcome.failed_compilations {
            failed_comps
                .entry(mod_id.as_str())
                .or_default()
                .insert(ss.as_str());
        }
        for module in &mut config.modules {
            if failed_mods.contains(module.id.as_str()) {
                for compilation in &mut module.compilations {
                    compilation.generated_sources_incomplete = true;
                }
                continue;
            }
            if let Some(names) = failed_comps.get(module.id.as_str()) {
                let mut matched = 0usize;
                for compilation in &mut module.compilations {
                    if names.contains(compilation.name.as_str()) {
                        compilation.generated_sources_incomplete = true;
                        matched += 1;
                    }
                }
                if matched < names.len() {
                    for compilation in &mut module.compilations {
                        compilation.generated_sources_incomplete = true;
                    }
                }
            }
        }
    }

    let summary = || {
        if outcome.reasons.is_empty() {
            "source generation was incomplete".to_owned()
        } else {
            outcome.reasons.join("\n")
        }
    };
    match config
        .failed_builds
        .iter_mut()
        .find(|failed| failed.path == ".")
    {
        Some(root) => {
            // Preserve the one-line-per-module format of `vlieResolutionFailureReport`:
            // only append lines for modules whose generator failure isn't already
            // reported in the root entry (or when generation failed globally).
            if outcome.all_failed {
                let text = summary();
                if !root.error.contains(&text) {
                    if !root.error.is_empty() {
                        root.error.push('\n');
                    }
                    root.error.push_str(&text);
                }
            } else {
                let mut by_module: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
                for mod_id in &outcome.failed_modules {
                    by_module.entry(mod_id.as_str()).or_default();
                }
                for (mod_id, ss) in &outcome.failed_compilations {
                    by_module
                        .entry(mod_id.as_str())
                        .or_default()
                        .insert(ss.as_str());
                }
                for (mod_id, sets) in by_module {
                    let prefix = format!("module {mod_id}:");
                    if root.error.lines().any(|line| line.starts_with(&prefix)) {
                        continue;
                    }
                    if !root.error.is_empty() {
                        root.error.push('\n');
                    }
                    if sets.is_empty() {
                        let _ = write!(root.error, "module {mod_id}: source generation failed");
                    } else {
                        let joined: Vec<&str> = sets.into_iter().collect();
                        let _ = write!(
                            root.error,
                            "module {mod_id}: source generation failed ({})",
                            joined.join(", ")
                        );
                    }
                }
            }
        }
        None => config.failed_builds.push(FailedBuild {
            path: ".".into(),
            error: summary(),
            unresolved_only: true,
            downloads: Vec::new(),
        }),
    }
}

/// Reports `warning` unless this sync already has.
fn report_once(warning: &str, reported: &mut FxHashSet<String>, options: &SyncOptions) {
    if reported.insert(warning.to_owned()) {
        options.report_warn(&format!("Warning: {warning}"));
    }
}

/// Parse an absolute Gradle task path from the failure report. Only a
/// task path can be forwarded as the operand of the exclusion option.
fn unplannable_task_path(line: &str) -> Option<&str> {
    let (_, rest) = line.split_once("Could not determine the dependencies of task '")?;
    let (task, _) = rest.split_once('\'')?;
    gradle_task_module(task).map(|_| task)
}

/// The task Gradle's failure report says it could not determine the
/// dependencies of, and the first cause it gives. `None` for the tasks the
/// sync itself asks for, which must not be excluded.
pub fn unplannable_task(stderr: &str) -> Option<(&str, &str)> {
    let mut lines = stderr.lines().map(str::trim);
    let task = lines.find_map(unplannable_task_path)?;
    if matches!(
        task.rsplit(':').next(),
        Some("vlieGenerate" | "vliePrepareClasspath" | "vlieProjectModel")
    ) {
        return None;
    }
    let cause = lines
        .find_map(|line| line.strip_prefix("> "))
        .unwrap_or("no cause given");
    Some((task, cause))
}

/// When `:vlieGenerate` (or a subproject's `vlieGenerate`) itself failed to
/// plan, return that task path so generation failure is still attributed.
fn unplannable_vlie_generate(stderr: &str) -> Option<&str> {
    stderr.lines().map(str::trim).find_map(|line| {
        let task = unplannable_task_path(line)?;
        (task == ":vlieGenerate" || task.ends_with(":vlieGenerate")).then_some(task)
    })
}
