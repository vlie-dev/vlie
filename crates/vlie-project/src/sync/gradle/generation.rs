// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Gradle source-generation (`vlieGenerate`) driver, per-compilation failure
//! attribution, native protoc-plugin skip retention, and recovery persistence.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Serialize};

use super::super::config::{FailedBuild, ProjectConfig};
use super::super::options::{SyncError, SyncOptions};
use super::{invoke_gradle, missing_protoc_plugins, prefixed_lines};

/// The most tasks one generation run leaves out before it gives up.
const MAX_EXCLUDED_TASKS: usize = 16;

/// Persistent record of source-generation failures or skipped native codegen
/// plugins for one Gradle model extraction, stored beside `sync-output.json`
/// so interrupted sync recovery never drops generator attribution.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct GenerationOutcome {
    /// Whether source generation failed globally (invocation error, root
    /// `:vlieGenerate` planning failure, or non-zero exit with no attributable
    /// task or source set).
    #[serde(default)]
    pub(super) all_failed: bool,
    /// Modules whose generators failed without a specific source-set owner.
    #[serde(default)]
    pub(super) failed_modules: Vec<String>,
    /// Specific `(module, source_set)` pairs whose generators failed, could
    /// not be planned or created, or skipped a missing native codegen plugin.
    #[serde(default)]
    pub(super) failed_compilations: Vec<(String, String)>,
    /// Concise human-readable lines describing what generation left out,
    /// recorded in the root `FailedBuild` entry so the model is never reported
    /// or cached as complete.
    #[serde(default)]
    pub(super) reasons: Vec<String>,
}

impl GenerationOutcome {
    pub(super) fn is_empty(&self) -> bool {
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

    pub(super) fn record_compilation(&mut self, module: String, source_set: String) {
        let pair = (module, source_set);
        if !self.failed_compilations.contains(&pair) {
            self.failed_compilations.push(pair);
        }
    }

    pub(super) fn record_reason(&mut self, reason: String) {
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
pub(super) struct GenerationState {
    pub(super) reported: FxHashSet<String>,
    pub(super) skipped_native: GenerationOutcome,
    pub(super) outcome: GenerationOutcome,
}

impl GenerationState {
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

/// Sidecar path storing [`GenerationOutcome`] beside `sync-output.json`.
pub(super) fn state_path_for(output_path: &Path) -> PathBuf {
    output_path.with_file_name("sync-generation.json")
}

/// Persist `outcome` beside `output_path` so interrupted recovery restores it.
pub(super) fn save_outcome(output_path: &Path, outcome: &GenerationOutcome) {
    let path = state_path_for(output_path);
    if outcome.is_empty() {
        let _ = std::fs::remove_file(&path);
        return;
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(bytes) = serde_json::to_vec(outcome) {
        let _ = std::fs::write(&path, bytes);
    }
}

/// Load a persisted [`GenerationOutcome`] beside `output_path`, if present.
pub(super) fn load_outcome(output_path: &Path) -> GenerationOutcome {
    let path = state_path_for(output_path);
    let Ok(bytes) = std::fs::read(&path) else {
        return GenerationOutcome::default();
    };
    serde_json::from_slice(&bytes).unwrap_or_default()
}

/// Remove `output_path` and its companion generation-state sidecar.
pub(crate) fn remove_raw_files(output_path: &Path) {
    let _ = std::fs::remove_file(output_path);
    let _ = std::fs::remove_file(state_path_for(output_path));
}

/// Runs `vlieGenerate` before `vlieProjectModel` so generated sources exist on
/// disk when the model is extracted, attributing every failed, unplannable, or
/// skipped generator to its owning compilation(s).
///
/// # Errors
///
/// An error that [`SyncError::ends_sync`], which no later run would avoid.
pub(super) fn run_generation(
    gradle: &Path,
    model_args: &mut Vec<PathBuf>,
    root: &Path,
    java_home: &str,
    options: &SyncOptions,
    state: &mut GenerationState,
) -> Result<Option<std::process::Output>, SyncError> {
    let mut args: Vec<PathBuf> = model_args
        .iter()
        .map(|a| {
            if a.as_os_str() == "vlieProjectModel" {
                PathBuf::from("vlieGenerate")
            } else {
                a.clone()
            }
        })
        .chain(std::iter::once(PathBuf::from("--continue")))
        .collect();
    let mut task_owners: FxHashMap<String, Vec<(String, String)>> = FxHashMap::default();
    match plan_generation(
        gradle,
        &mut args,
        root,
        java_home,
        options,
        &mut task_owners,
        state,
    ) {
        Ok(output) => {
            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr);
                let missing = missing_protoc_plugins(&stderr);
                if !missing.is_empty() && !has_skip_native_codegen(model_args) {
                    record_missing_protoc_plugins(
                        &missing,
                        &task_owners,
                        &mut state.skipped_native,
                    );
                    options.report_warn(&format!(
                        "Warning: protoc plugins whose executable is missing ({}); \
                         generating without them.",
                        missing.join("; ")
                    ));
                    let mut fallback = args.clone();
                    fallback.push(PathBuf::from("-PvlieSkipNativeCodegen=true"));
                    match plan_generation(
                        gradle,
                        &mut fallback,
                        root,
                        java_home,
                        options,
                        &mut task_owners,
                        state,
                    ) {
                        Ok(retry) if retry.status.success() => {
                            model_args.push(PathBuf::from("-PvlieSkipNativeCodegen=true"));
                            state.outcome.merge_from(&state.skipped_native);
                            return Ok(Some(retry));
                        }
                        Err(e) if e.ends_sync() => return Err(e),
                        Ok(retry) => {
                            state.outcome.merge_from(&state.skipped_native);
                            let retry_summary = collect_failed_generator_tasks(
                                &retry,
                                &task_owners,
                                &mut state.outcome,
                            );
                            if retry_summary.generator_failures == 0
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
                let summary =
                    collect_failed_generator_tasks(&output, &task_owners, &mut state.outcome);
                let only_user_compile_errors = !before
                    && summary.generator_failures == 0
                    && summary.ignored_compile_failures > 0;
                if !only_user_compile_errors {
                    if !state.outcome.has_attribution() && !before {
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
    gradle: &Path,
    args: &mut Vec<PathBuf>,
    root: &Path,
    java_home: &str,
    options: &SyncOptions,
    task_owners: &mut FxHashMap<String, Vec<(String, String)>>,
    state: &mut GenerationState,
) -> Result<std::process::Output, SyncError> {
    let mut excluded = 0;
    loop {
        let output = invoke_gradle(gradle, args, root, java_home, options)?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        collect_task_owners(&stderr, task_owners);
        collect_skipped_generators(
            &stderr,
            task_owners,
            &mut state.outcome,
            &mut state.skipped_native,
        );
        for warning in prefixed_lines(&stderr, "vlie-generator-warning: ") {
            record_generator_warning(warning, task_owners, &mut state.outcome);
            report_once(warning, &mut state.reported, options);
        }
        if output.status.success() || excluded == MAX_EXCLUDED_TASKS {
            return Ok(output);
        }
        if let Some(vlie_gen) = unplannable_vlie_generate(&stderr) {
            record_vlie_generate_failure(vlie_gen, &mut state.outcome);
            return Ok(output);
        }
        let Some((task, cause)) = unplannable_task(&stderr) else {
            return Ok(output);
        };
        if args.iter().any(|arg| arg.as_os_str() == task) {
            return Ok(output);
        }
        attribute_task_failure(task, task_owners, &mut state.outcome);
        state.outcome.record_reason(format!(
            "source generation left out task {task}, which cannot be planned: {cause}"
        ));
        report_once(
            &format!("source generation left out task {task}, which cannot be planned: {cause}"),
            &mut state.reported,
            options,
        );
        args.push(PathBuf::from("--exclude-task"));
        args.push(PathBuf::from(task));
        excluded += 1;
    }
}

fn collect_task_owners(stderr: &str, owners: &mut FxHashMap<String, Vec<(String, String)>>) {
    for line in prefixed_lines(stderr, "vlie-generator-owner: ") {
        let mut parts = line.split_whitespace();
        let Some(task) = parts.next() else {
            continue;
        };
        let Some(module) = parts.next() else {
            continue;
        };
        let Some(source_set) = parts.next() else {
            continue;
        };
        let entry = owners.entry(task.to_owned()).or_default();
        let pair = (module.to_owned(), source_set.to_owned());
        if !entry.contains(&pair) {
            entry.push(pair);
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
                target.record_compilation(module, ss.to_owned());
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
            skipped_native.record_module(module);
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
    Some((module, ss))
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
        outcome.record_module(module);
    } else {
        outcome.all_failed = true;
    }
}

fn record_vlie_generate_failure(task: &str, outcome: &mut GenerationOutcome) {
    match gradle_task_module(task) {
        Some(module) if module != ":" => outcome.record_module(module),
        _ => outcome.all_failed = true,
    }
    outcome.record_reason(format!("source generation task {task} failed"));
}

fn gradle_task_module(task: &str) -> Option<String> {
    let (prefix, _) = task.rsplit_once(':')?;
    Some(if prefix.is_empty() {
        ":".to_owned()
    } else {
        prefix.to_owned()
    })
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

#[derive(Default)]
struct FailedTaskSummary {
    generator_failures: usize,
    ignored_compile_failures: usize,
}

/// Returns `true` when `task` is a JVM language compile task rather than a
/// dedicated source generator (`ksp*`, `kapt*`, `generate*`).
fn is_compile_task(task: &str) -> bool {
    let name = task.rsplit(':').next().unwrap_or(task);
    name.strip_prefix("compile").is_some_and(|rest| {
        rest.chars().next().is_some_and(char::is_uppercase)
            && ["Java", "Kotlin", "Groovy", "Scala"]
                .iter()
                .any(|lang| rest.contains(lang))
    })
}

fn is_java_compile_task(task: &str) -> bool {
    let name = task.rsplit(':').next().unwrap_or(task);
    name.strip_prefix("compile").is_some_and(|rest| {
        rest.chars().next().is_some_and(char::is_uppercase) && rest.contains("Java")
    })
}

fn is_gradle_section_boundary(trimmed: &str) -> bool {
    trimmed.starts_with("Execution failed for task '")
        || trimmed.starts_with("* What went wrong:")
        || trimmed.starts_with("* Try:")
        || trimmed.starts_with("* Get more help")
        || trimmed.starts_with("* Exception is:")
        || trimmed.starts_with("BUILD FAILED")
        || trimmed.starts_with("Deprecated Gradle features")
        || (trimmed.len() >= 5 && trimmed.bytes().all(|b| b == b'='))
}

/// Collects the lines belonging to each `Execution failed for task '<task>'.`
/// block in Gradle's failure report.
fn parse_task_failure_blocks(stderr: &str) -> FxHashMap<String, Vec<String>> {
    let mut blocks: FxHashMap<String, Vec<String>> = FxHashMap::default();
    let mut current_task: Option<String> = None;
    for line in stderr.lines() {
        let trimmed = line.trim();
        if let Some(task) = trimmed
            .strip_prefix("Execution failed for task '")
            .and_then(|rest| rest.split_once('\''))
            .map(|(task, _)| task)
        {
            current_task = Some(task.to_owned());
            blocks.entry(task.to_owned()).or_default();
            continue;
        }
        if is_gradle_section_boundary(trimmed) {
            current_task = None;
            continue;
        }
        if let Some(task) = &current_task
            && let Some(lines) = blocks.get_mut(task)
        {
            lines.push(line.to_owned());
        }
    }
    blocks
}

fn line_indicates_annotation_processor_failure(line: &str, is_java_with_owner: bool) -> bool {
    let trimmed = line.trim();
    trimmed.contains("An annotation processor threw an uncaught exception")
        || trimmed.contains("javax.annotation.processing.Processor")
        || trimmed.contains("Bad service configuration file")
        || trimmed.contains("Annotation processor '")
        || trimmed.contains("Could not instantiate an instance of processor")
        || trimmed.contains("Annotation processing failed")
        || (is_java_with_owner && trimmed.starts_with("error: "))
}

fn is_user_source_compile_failure(
    task: &str,
    block_lines: Option<&[String]>,
    full_stderr: &str,
    has_registered_owner: bool,
) -> bool {
    if !is_compile_task(task) {
        return false;
    }
    let Some(lines) = block_lines else {
        return false;
    };
    let is_compilation_cause = lines.iter().any(|line| {
        let cause = line.trim().trim_start_matches(['>', ' ']);
        cause.starts_with("Compilation failed")
            || cause.starts_with("Compilation error")
            || cause.starts_with("Kotlin compilation failed")
    });
    if !is_compilation_cause {
        return false;
    }
    let is_java_with_owner = has_registered_owner && is_java_compile_task(task);
    let detail_lines: Vec<&str> = lines
        .iter()
        .map(String::as_str)
        .map(str::trim)
        .filter(|l| {
            !l.is_empty()
                && !l.starts_with("> Compilation failed")
                && !l.starts_with("> Compilation error")
                && !l.starts_with("> Kotlin compilation failed")
                && !l.starts_with("> A failure occurred while executing")
        })
        .collect();
    let has_ap_failure = if detail_lines.is_empty() {
        full_stderr
            .lines()
            .any(|line| line_indicates_annotation_processor_failure(line, is_java_with_owner))
    } else {
        detail_lines
            .iter()
            .any(|line| line_indicates_annotation_processor_failure(line, is_java_with_owner))
    };
    !has_ap_failure
}

fn collect_failed_generator_tasks(
    output: &std::process::Output,
    task_owners: &FxHashMap<String, Vec<(String, String)>>,
    outcome: &mut GenerationOutcome,
) -> FailedTaskSummary {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let failure_blocks = parse_task_failure_blocks(&stderr);
    let mut seen: FxHashSet<String> = FxHashSet::default();
    let mut summary = FailedTaskSummary::default();
    for line in stdout.lines().chain(stderr.lines()) {
        let trimmed = line.trim();
        let task = trimmed
            .strip_prefix("> Task ")
            .and_then(|rest| rest.strip_suffix(" FAILED"))
            .or_else(|| {
                trimmed
                    .strip_prefix("Execution failed for task '")
                    .and_then(|rest| rest.split_once('\''))
                    .map(|(task, _)| task)
            });
        let Some(task) = task else {
            continue;
        };
        if !seen.insert(task.to_owned()) {
            continue;
        }
        if task == ":vlieGenerate" || task.ends_with(":vlieGenerate") {
            record_vlie_generate_failure(task, outcome);
            summary.generator_failures += 1;
            continue;
        }
        let has_registered_owner = task_owners.contains_key(task);
        if is_user_source_compile_failure(
            task,
            failure_blocks.get(task).map(Vec::as_slice),
            &stderr,
            has_registered_owner,
        ) {
            summary.ignored_compile_failures += 1;
            continue;
        }
        attribute_task_failure(task, task_owners, outcome);
        outcome.record_reason(format!("source generator task {task} failed"));
        summary.generator_failures += 1;
    }
    summary
}

/// Apply `outcome` to `config`: mark affected compilations
/// `generated_sources_incomplete` and record a root `FailedBuild` summary so
/// the model is never reported or cached as complete (REQ-8698).
pub(super) fn apply_generation_outcome(config: &mut ProjectConfig, outcome: &GenerationOutcome) {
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
        for mod_id in &outcome.failed_modules {
            if let Some(module) = config.modules.iter_mut().find(|m| &m.id == mod_id) {
                for compilation in &mut module.compilations {
                    compilation.generated_sources_incomplete = true;
                }
            }
        }
        for (mod_id, ss) in &outcome.failed_compilations {
            let Some(module) = config.modules.iter_mut().find(|m| &m.id == mod_id) else {
                continue;
            };
            let mut matched = false;
            for compilation in &mut module.compilations {
                if &compilation.name == ss {
                    compilation.generated_sources_incomplete = true;
                    matched = true;
                }
            }
            if !matched {
                for compilation in &mut module.compilations {
                    compilation.generated_sources_incomplete = true;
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
        }),
    }
}

/// Reports `warning` unless this sync already has.
fn report_once(warning: &str, reported: &mut FxHashSet<String>, options: &SyncOptions) {
    if reported.insert(warning.to_owned()) {
        options.report_warn(&format!("Warning: {warning}"));
    }
}

/// The task Gradle's failure report says it could not determine the
/// dependencies of, and the first cause it gives. `None` for the tasks the
/// sync itself asks for, which must not be excluded.
pub(super) fn unplannable_task(stderr: &str) -> Option<(&str, &str)> {
    let mut lines = stderr.lines().map(str::trim);
    let task = lines.find_map(|line| {
        let (_, rest) = line.split_once("Could not determine the dependencies of task '")?;
        rest.split_once('\'').map(|(task, _)| task)
    })?;
    if task.ends_with(":vlieGenerate") {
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
        let (_, rest) = line.split_once("Could not determine the dependencies of task '")?;
        let (task, _) = rest.split_once('\'')?;
        (task == ":vlieGenerate" || task.ends_with(":vlieGenerate")).then_some(task)
    })
}

#[cfg(test)]
#[path = "generation_tests.rs"]
mod tests;
