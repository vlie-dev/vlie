// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Gradle sync: invoke Gradle with an init script to extract the project model.

use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::process::Command;

use rustc_hash::FxHashSet;
use vlie_common::jdk_feature_version;

mod generation;
mod retry;

pub(crate) use generation::remove_raw_files;
use generation::{
    GenerationOutcome, GenerationState, apply_generation_outcome, load_outcome, run_generation,
    save_outcome,
};

use super::Extracted;
use super::config::{FailedBuild, ProjectConfig};
use super::model_file::ModelError;
use super::options::{BuildTool, SyncError, SyncOptions};
use super::refinement::ExtractionScope;
use super::tool;

/// Where, under a build's root, the init script writes the model a Gradle
/// run extracts, before the sync post-processes and promotes it.
const SYNC_OUTPUT: &str = ".vlie/sync-output.json";

/// Why a model recovered from an interrupted sync is incomplete, as its
/// root build's entry in [`ProjectConfig::failed_builds`] says.
const INTERRUPTED: &str = "an earlier sync was interrupted after Gradle wrote this model; \
     re-run `vlie sync --resync` to rebuild it";

/// Sync the Gradle build at `root` alone, with no build nested in it, and
/// write its model to `.vlie/project.json`.
///
/// Uses a Gradle init script that hooks into the Tooling API to extract
/// the resolved model. The model returned is the one written, the user's
/// working set included (REQ-9907). Under [`SyncOptions::resync`] the model
/// an earlier sync left is removed first, so a resync that fails leaves none
/// (REQ-8698).
///
/// # Errors
///
/// A [`SyncError`] when the sync wrote no model: no Gradle, no JVM, a Gradle
/// that ran past [`SyncOptions::timeout`], or one that wrote no model.
#[cfg(test)]
fn sync_gradle(root: &Path, options: &SyncOptions) -> Result<ProjectConfig, SyncError> {
    sync_gradle_on(root, options, &Jvms::of_host())
}

/// The JVMs a Gradle sync can run Gradle on.
struct Jvms {
    /// The home Gradle runs on unless a failure says to change it, the
    /// environment's `JAVA_HOME`.
    default: String,
    /// Every installed JDK home, as [`discover_java_installations`] finds them.
    installed: Vec<PathBuf>,
}

impl Jvms {
    /// The JVMs of the host the sync runs on.
    fn of_host() -> Self {
        Self {
            default: std::env::var("JAVA_HOME").ok().unwrap_or_default(),
            installed: discover_java_installations(),
        }
    }
}

/// [`sync_gradle`] with the JVMs it may run Gradle on.
#[cfg(test)]
fn sync_gradle_on(
    root: &Path,
    options: &SyncOptions,
    jvms: &Jvms,
) -> Result<ProjectConfig, SyncError> {
    let options = options
        .clone()
        .with_trust_policy(crate::TrustPolicy::ClientTrusted);
    super::sync_alone(root, &options, || {
        extract_on(root, &options, jvms, ExtractionScope::Root)
    })
}

/// The model of the Gradle build at `root` alone, which the caller writes:
/// its [`Extracted::raw_output`] is the `sync-output.json` Gradle wrote it
/// to.
///
/// # Errors
///
/// A [`SyncError`] when Gradle gave no model.
pub(super) fn extract(
    root: &Path,
    options: &SyncOptions,
    scope: ExtractionScope,
) -> Result<Extracted, SyncError> {
    extract_on(root, options, &Jvms::of_host(), scope)
}

pub(super) fn raw_output_path(root: &Path) -> PathBuf {
    root.join(SYNC_OUTPUT)
}

/// [`extract`] with the JVMs it may run Gradle on.
fn extract_on(
    root: &Path,
    options: &SyncOptions,
    jvms: &Jvms,
    scope: ExtractionScope,
) -> Result<Extracted, SyncError> {
    let gradle = find_gradle(root, options)?;
    let result = extract_on_binary(root, options, jvms, &gradle, scope);
    let Err(SyncError::GradleFailed(message)) = &result else {
        return result;
    };
    let wrapper_release = wrapper_release(&gradle);
    let uses_wrapper = gradle.file_stem().is_some_and(|stem| stem == "gradlew");
    if uses_wrapper
        && !(wrapper_release.is_some_and(|release| release.major >= 9)
            && retry::is_gradle_9_plugin_incompatibility(message))
    {
        return result;
    }
    let installed = retry::discover_gradle_installations();
    if let Some(selected) = retry::newest_gradle_8(&installed)
        && !retry::same_binary(&gradle, &selected.binary)
    {
        options.report_warn(&format!(
            "Retrying with Gradle {}.{}.{}",
            selected.release.major, selected.release.minor, selected.patch
        ));
        return extract_on_binary(root, options, jvms, &selected.binary, scope);
    }
    result
}

fn extract_on_binary(
    root: &Path,
    options: &SyncOptions,
    jvms: &Jvms,
    gradle: &Path,
    scope: ExtractionScope,
) -> Result<Extracted, SyncError> {
    let script = bundled_gradle_init_script()?;
    let mut java_home = jvms.default.clone();
    let result = extract_model(root, options, jvms, gradle, &script, &mut java_home, scope);
    // Stop only daemons that this sync created, even if extraction failed.
    if script.registry().is_dir() {
        let _ = invoke_gradle(
            gradle,
            &[script.registry_option(), "--stop".into(), "--quiet".into()],
            root,
            &java_home,
            &options.cleanup_options(),
        );
    }
    result
}

fn extract_model(
    root: &Path,
    options: &SyncOptions,
    jvms: &Jvms,
    gradle: &Path,
    script: &InitScript,
    java_home: &mut String,
    scope: ExtractionScope,
) -> Result<Extracted, SyncError> {
    let output_path = root.join(SYNC_OUTPUT);

    // A model recovered from an interrupted run, or salvaged from a run that
    // failed after writing it, may lack what the failing part would have
    // contributed, so the root build's entry in `failed_builds` says so and
    // the model is never reported as complete (REQ-8698). Both go through
    // the same post-processing as a model from a clean run.
    let (mut raw, failure, generation_outcome) = match recover_interrupted(&output_path, options)? {
        Some((recovered, outcome)) => {
            tracing::warn!(
                root = %root.display(),
                modules = recovered.modules.len(),
                "recovered the model an interrupted sync left, recorded as incomplete; run \
                 `vlie sync --resync` to rebuild it"
            );
            (recovered, Some(INTERRUPTED.to_string()), outcome)
        }
        None => {
            let ctx = ModelRunContext {
                gradle,
                script,
                root,
                output_path: &output_path,
                jvms,
                options,
                scope,
            };
            let run = run_model(&ctx, java_home)?;
            (run.raw, run.failure, run.generation_outcome)
        }
    };
    apply_generation_outcome(&mut raw, &generation_outcome);
    sync_and_merge_buildsrc(root, gradle, script, java_home, options, &mut raw)?;
    drop_kotlin_dsl_roots(&mut raw);
    drop_javac_operands(&mut raw);
    pin_legacy_source_platform(&mut raw, java_home, &jvms.installed);
    if let Some(error) = failure {
        record_root_failure(&mut raw, error);
    }
    // The raw output is removed only once the model is written, which is
    // what makes its presence mean "an earlier sync didn't finish", which
    // `recover_interrupted` relies on.
    Ok(Extracted {
        config: raw,
        raw_output: Some(output_path),
    })
}

/// Records why the root build did not finish in `raw`'s entry for it. The
/// init script's own entry, which names what lenient resolution left out,
/// is the same build's, so both causes share one entry: the exit or
/// interruption first, then the unresolved dependencies.
fn record_root_failure(raw: &mut ProjectConfig, error: String) {
    match raw
        .failed_builds
        .iter_mut()
        .find(|failed| failed.path == ".")
    {
        Some(root) => {
            root.error = format!("{error}\n{}", root.error);
            root.unresolved_only = false;
        }
        None => raw.failed_builds.insert(
            0,
            FailedBuild {
                path: ".".into(),
                error,
                unresolved_only: false,
            },
        ),
    }
}

/// The model an interrupted earlier run left at `output_path`, which the
/// sync recovers rather than spend the whole run again: `sync-output.json`
/// is removed once the model is written, so finding one means an earlier run
/// produced a model and the sync then didn't finish, because Gradle failed
/// after writing it, a nested build ended the sync, or the process was
/// interrupted. elasticsearch spends fourteen minutes regenerating a
/// byte-identical file.
///
/// `None` under `--resync`, which reuses nothing, and for a file that
/// doesn't parse, as a run killed mid-write leaves it; both are removed, so
/// the run that follows reads only its own output.
fn recover_interrupted(
    output_path: &Path,
    options: &SyncOptions,
) -> Result<Option<(ProjectConfig, GenerationOutcome)>, SyncError> {
    let remove = || {
        let _ = std::fs::remove_file(generation::state_path_for(output_path));
        match std::fs::remove_file(output_path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(SyncError::from(error)),
        }
    };
    if options.resync {
        remove()?;
        return Ok(None);
    }
    let file = match std::fs::File::open(output_path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    match serde_json::from_reader(std::io::BufReader::new(file)) {
        Ok(recovered) => Ok(Some((recovered, load_outcome(output_path)))),
        Err(error) if error.is_io() => Err(SyncError::IoError(error.into())),
        Err(_) => {
            remove()?;
            Ok(None)
        }
    }
}

/// Inputs shared across the Gradle generation and model-extraction phases.
struct ModelRunContext<'a> {
    gradle: &'a Path,
    script: &'a InitScript,
    root: &'a Path,
    output_path: &'a Path,
    jvms: &'a Jvms,
    options: &'a SyncOptions,
    scope: ExtractionScope,
}

/// What the model run of a Gradle sync gave.
struct ModelRun {
    /// The model as the init script wrote it.
    raw: ProjectConfig,
    /// The first relevant lines Gradle reported, when it failed after
    /// writing the model.
    failure: Option<String>,
    /// Source-generation failures or skipped native codegen plugins attributed
    /// during `vlieGenerate`.
    generation_outcome: GenerationOutcome,
}

/// Advertises every installed JDK to Gradle's toolchain resolution, so a
/// build asking for another Java version than `JAVA_HOME`'s gets one that is
/// already installed rather than a download, which fails without a configured
/// repository. The paths only add candidates to Gradle's own detection.
///
/// A release from [`GradleRelease::TOOLCHAIN_PATHS_AS_SYSTEM_PROPERTY`] takes
/// them as a system property: it deprecates the project property, which fails
/// a build running with `org.gradle.warning.mode=fail`. Older releases, and
/// one of unknown version, read the project property only.
fn toolchain_paths_arg(release: Option<GradleRelease>, installed: &[PathBuf]) -> Option<PathBuf> {
    if installed.is_empty() {
        return None;
    }
    let joined = installed
        .iter()
        .map(|p| p.display().to_string())
        .collect::<Vec<_>>()
        .join(",");
    let flag = if release.is_some_and(|r| r >= GradleRelease::TOOLCHAIN_PATHS_AS_SYSTEM_PROPERTY) {
        "-D"
    } else {
        "-P"
    };
    Some(format!("{flag}org.gradle.java.installations.paths={joined}").into())
}

/// Run the build's source generators and then the model task, on a JVM the
/// build's Gradle runs on, and read the model it writes to `ctx.output_path`.
///
/// # Errors
///
/// What [`tool::run`] gives, a network failure (REQ-1140), or
/// [`SyncError::GradleFailed`] with the first relevant lines of its report
/// (REQ-1142), when Gradle wrote no model.
fn run_model(
    ctx: &ModelRunContext<'_>,
    java_home_used: &mut String,
) -> Result<ModelRun, SyncError> {
    let ModelRunContext {
        gradle,
        script,
        root,
        output_path,
        jvms,
        options,
        scope,
    } = *ctx;
    let release = wrapper_release(gradle).or_else(|| retry::installed_release(gradle));
    let mut args = script.model_args(release);

    if options.offline {
        args.push("--offline".into());
    }

    if options.verbose {
        args.push("--info".into());
    }

    args.extend(toolchain_paths_arg(release, &jvms.installed));

    // The JVM Gradle runs on must be one it can run on, which only a
    // failure says: a build whose settings plugins need a newer JVM than
    // `JAVA_HOME` (micronaut-core's needs 25), or a Gradle older than the
    // JVM, which can't read its class files (disruptor's Gradle 8.10 on 25).
    // Generation runs first, so its failure picks the JVM both runs use.
    // Generator warnings already reported, so a repeated run adds none.
    let mut gen_state = GenerationState::default();
    let generation = run_generation(
        gradle,
        &mut args,
        root,
        java_home_used,
        options,
        &mut gen_state,
    )?;
    if let Some(other) = generation.as_ref().and_then(|out| {
        fitting_java_home(
            &String::from_utf8_lossy(&out.stderr),
            release,
            java_home_used,
            &jvms.installed,
            options,
        )
    }) {
        *java_home_used = other.to_string_lossy().into_owned();
        gen_state.reset_for_retry(&args);
        run_generation(
            gradle,
            &mut args,
            root,
            java_home_used,
            options,
            &mut gen_state,
        )?;
    }
    save_outcome(output_path, &gen_state.outcome);
    let mut output = invoke_gradle(gradle, &args, root, java_home_used, options)?;
    if !output.status.success() {
        // A model run that wrote no model on a JVM its Gradle doesn't run on
        // failed for that, whatever its message (REQ-0996): Gradle 6.0.1
        // on Java 25 fails as its Groovy can't initialize.
        let other = fitting_java_home(
            &String::from_utf8_lossy(&output.stderr),
            release,
            java_home_used,
            &jvms.installed,
            options,
        )
        .or_else(|| {
            if output_path.exists() {
                return None;
            }
            supported_java_home(release?, java_home_used, &jvms.installed, options)
        });
        if let Some(other) = other
            && other.to_string_lossy() != java_home_used.as_str()
        {
            *java_home_used = other.to_string_lossy().into_owned();
            remove_raw_files(output_path);
            gen_state.reset_for_retry(&args);
            run_generation(
                gradle,
                &mut args,
                root,
                java_home_used,
                options,
                &mut gen_state,
            )?;
            save_outcome(output_path, &gen_state.outcome);
            output = invoke_gradle(gradle, &args, root, java_home_used, options)?;
        }
    }

    if !output.status.success()
        && !output_path.exists()
        && retry::needs_dead_jcenter_plugin_substitution(&String::from_utf8_lossy(&output.stderr))
        && !args
            .iter()
            .any(|arg| arg.as_os_str() == "-PvlieSubstituteDeadJcenterPlugins=true")
    {
        options
            .report_warn("Retrying with the supported JFrog plugin from the build's repositories");
        args.push("-PvlieSubstituteDeadJcenterPlugins=true".into());
        gen_state.reset_for_retry(&args);
        run_generation(
            gradle,
            &mut args,
            root,
            java_home_used,
            options,
            &mut gen_state,
        )?;
        save_outcome(output_path, &gen_state.outcome);
        output = invoke_gradle(gradle, &args, root, java_home_used, options)?;
    }

    // Retry an included build under its trusted enclosing build's dependency
    // verification policy when standalone verification could not load it.
    if !output.status.success()
        && !output_path.exists()
        && release.is_none_or(|r| r >= GradleRelease::DEPENDENCY_VERIFICATION)
        && String::from_utf8_lossy(&output.stderr).contains("Dependency verification failed")
        && let Some(outer) = gradle.parent()
        && let Ok(included) = root
            .canonicalize()
            .map(|p| crate::trust::strip_verbatim_prefix(&p))
        && included != outer
        && included.starts_with(outer)
        && outer.join("gradle/verification-metadata.xml").is_file()
        && super::ensure_workspace_trusted(outer, options, "Gradle").is_ok()
    {
        let mut target = std::ffi::OsString::from("-Dvlie.includedBuild=");
        target.push(included);
        args.push(target.into());
        gen_state.reset_for_retry(&args);
        run_generation(
            gradle,
            &mut args,
            outer,
            java_home_used,
            options,
            &mut gen_state,
        )?;
        save_outcome(output_path, &gen_state.outcome);
        match invoke_gradle(gradle, &args, outer, java_home_used, options) {
            Ok(retry) if output_path.exists() => output = retry,
            Err(error) if error.ends_sync() => return Err(error),
            _ => {}
        }
    }

    // A build that produced a model produced a model, whatever its exit code
    // says. The two are genuinely independent: `vlieProjectModel` runs in
    // `doLast` and writes its output, and Gradle can still fail the build
    // afterwards for reasons that have nothing to do with the model.
    //
    // elasticsearch is the case that forced this. It runs with deprecation
    // warnings promoted to failures, so after fourteen minutes of successful
    // work Gradle exits non-zero with "Deprecated Gradle features were used in
    // this build, making it incompatible with Gradle 10" — and the complete
    // 5.5 MB model, 524 modules and 716 resolved jars, was thrown away on the
    // exit code alone. A task failure in one unrelated subproject does the same.
    //
    // So: if the output exists and parses, use it, and record the failure in
    // the model, which then isn't complete (REQ-8698). If it does not exist or
    // doesn't parse, the exit code is the only evidence there is and the
    // failure stands. A model that parses and breaks a rule is the failure,
    // whatever the exit code, so the sync names the rule and module (REQ-1127).
    let parsed = std::fs::File::open(output_path)
        .ok()
        .map(|file| super::model_file::read_model_with_scope(std::io::BufReader::new(file), scope));
    let raw = match parsed {
        Some(Ok(raw)) => raw,
        Some(Err(ModelError::Invalid(violation))) => {
            remove_raw_files(output_path);
            return Err(violation.into());
        }
        Some(Err(ModelError::Path(error))) => return Err(error.into()),
        Some(Err(ModelError::Json(parse_error))) => {
            remove_raw_files(output_path);
            if output.status.success() {
                return Err(SyncError::ParseError(parse_error.to_string()));
            }
            return Err(tool::network_failure(&output, options.offline)
                .unwrap_or_else(|| SyncError::GradleFailed(model_error_lines(&output))));
        }
        None => {
            if output.status.success() {
                return Err(SyncError::ParseError(
                    "Gradle did not produce sync output".into(),
                ));
            }
            return Err(tool::network_failure(&output, options.offline)
                .unwrap_or_else(|| SyncError::GradleFailed(model_error_lines(&output))));
        }
    };
    let failure = (!output.status.success()).then(|| {
        // Visible, not silent: a model salvaged from a failed build may be
        // missing whatever the failing part would have contributed, and the
        // unresolved-reference rate in a corpus report is where that shows up.
        tracing::warn!(
            root = %root.display(),
            "Gradle exited with a failure but produced a model; using it, recorded as incomplete"
        );
        if let Some(network) = tool::network_failure(&output, options.offline) {
            tracing::warn!(
                root = %root.display(),
                error = %network,
                "the build needed the network"
            );
        }
        tool::error_lines(BuildTool::Gradle, &output)
    });

    for warning in build_warnings(&String::from_utf8_lossy(&output.stderr)) {
        options.report_warn(&format!("Warning: {warning}"));
    }

    Ok(ModelRun {
        raw,
        failure,
        generation_outcome: gen_state.outcome,
    })
}

fn model_error_lines(output: &std::process::Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    if let Some(start) = stderr.find("Dependency verification failed") {
        return stderr[start..]
            .lines()
            .take(20)
            .collect::<Vec<_>>()
            .join("\n");
    }
    tool::error_lines(BuildTool::Gradle, output)
}

/// The options every model run passes Gradle `release`, a release the
/// wrapper doesn't name being taken as a current one.
fn model_task_options(release: Option<GradleRelease>) -> Vec<PathBuf> {
    let mut options = vec![
        // The init script resolves each project's configurations directly
        // inside its task action. Under Gradle's parallel project execution
        // (many real builds enable `org.gradle.parallel=true`), one
        // project's task can end up resolving another project's
        // configuration through a `ProjectDependency` without the
        // exclusive lock Gradle requires for cross-project resolution,
        // failing with "was attempted without an exclusive lock". Forcing
        // serial execution for this one-time metadata extraction avoids the
        // whole class of error — correctness matters far more than speed
        // here.
        "--no-parallel".into(),
        // The model task resolves inside its task action, which Gradle
        // deprecates for artifact transforms, so a build's own
        // `org.gradle.warning.mode=fail` would fail Vlie's extraction, as
        // elasticsearch's did. The policy is for the build's tasks.
        "-Dorg.gradle.warning.mode=summary".into(),
        // Isolated Projects forbids exactly what a whole-build model query is:
        // reaching every project from one task. The init script walks
        // `rootProject.allprojects` and reads each project's source sets,
        // configurations and tasks, so on a build that turns the mode on
        // (`org.gradle.isolated-projects=true` in its own `gradle.properties`
        // — junit-framework does) the model task fails outright with "Project
        // ':x' cannot access 'Project.task' functionality on subprojects via
        // 'allprojects'", and the project gets no classpath at all even though
        // its own build is perfectly healthy.
        //
        // Turning it off for *this* invocation only relaxes a restriction on
        // what this one-off introspection may read; it changes nothing about
        // how the project itself builds, and no build runs here — the model
        // task configures and queries. The configuration cache goes with it
        // because Isolated Projects is built on top of it, and a cached
        // configuration is worth nothing to a task that runs once and whose
        // whole purpose is to observe the current state.
        //
        // The deeper fix is a model task that builds per-project models and
        // aggregates them, which is what the mode is designed to allow; that
        // is a rewrite of the init script's traversal rather than a flag.
        "-Dorg.gradle.isolated-projects=false".into(),
        // Keep the build JVM and Kotlin compiler scoped to this invocation.
        "--no-daemon".into(),
        // Failure text reaches the user, who never asked for color in it.
        "--console=plain".into(),
        "-Pkotlin.compiler.execution.strategy=in-process".into(),
    ];
    // Gradle before 6.6 has no configuration cache and fails the task on the
    // option, so only a release that has one is told to skip it (BUG-0996).
    if release.is_none_or(|r| r >= GradleRelease::CONFIGURATION_CACHE) {
        options.push("--no-configuration-cache".into());
    }
    options
}

/// A Gradle release, as its major and minor version.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct GradleRelease {
    major: u32,
    minor: u32,
}

impl GradleRelease {
    /// The first release with dependency verification.
    const DEPENDENCY_VERIFICATION: Self = Self::new(6, 2);

    /// The first release with a configuration cache.
    const CONFIGURATION_CACHE: Self = Self::new(6, 6);

    /// The first release that reads the toolchain installation paths from a
    /// system property.
    const TOOLCHAIN_PATHS_AS_SYSTEM_PROPERTY: Self = Self::new(9, 2);

    const fn new(major: u32, minor: u32) -> Self {
        Self { major, minor }
    }

    /// The release a distribution's file name names, as in
    /// `gradle-6.0.1-bin.zip` or `gradle-9.1.0-rc-2-all.zip`.
    fn from_distribution(name: &str) -> Option<Self> {
        let version = name.strip_prefix("gradle-")?.split('-').next()?;
        let mut parts = version.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next().map_or(Some(0), |m| m.parse().ok())?;
        Some(Self::new(major, minor))
    }

    /// The Java versions this release runs on, from the table "Java
    /// Compatibility" in Gradle's compatibility notes: Gradle 9 needs Java
    /// 17, and each Java version from 9 on runs the first release the table
    /// gives it and every later one. A release newer than the table's last
    /// row has no known ceiling.
    fn running_java(self) -> RangeInclusive<u32> {
        const FIRST_RUNNING: [(u32, GradleRelease); 19] = [
            (9, GradleRelease::new(4, 3)),
            (10, GradleRelease::new(4, 7)),
            (11, GradleRelease::new(5, 0)),
            (12, GradleRelease::new(5, 4)),
            (13, GradleRelease::new(6, 0)),
            (14, GradleRelease::new(6, 3)),
            (15, GradleRelease::new(6, 7)),
            (16, GradleRelease::new(7, 0)),
            (17, GradleRelease::new(7, 3)),
            (18, GradleRelease::new(7, 5)),
            (19, GradleRelease::new(7, 6)),
            (20, GradleRelease::new(8, 3)),
            (21, GradleRelease::new(8, 5)),
            (22, GradleRelease::new(8, 8)),
            (23, GradleRelease::new(8, 10)),
            (24, GradleRelease::new(8, 14)),
            (25, GradleRelease::new(9, 1)),
            (26, GradleRelease::new(9, 4)),
            (27, GradleRelease::new(9, 8)),
        ];
        let lowest = if self.major >= 9 { 17 } else { 8 };
        let newest_release = FIRST_RUNNING[FIRST_RUNNING.len() - 1].1;
        let highest = if self > newest_release {
            u32::MAX
        } else {
            FIRST_RUNNING
                .iter()
                .filter(|(_, first)| *first <= self)
                .map(|(java, _)| *java)
                .max()
                .unwrap_or(8)
        };
        lowest..=highest
    }
}

/// The Gradle release the wrapper `gradle` downloads, from the
/// `distributionUrl` of the `gradle/wrapper/gradle-wrapper.properties` beside
/// it; `None` for a Gradle on `PATH` or a URL that names no release.
fn wrapper_release(gradle: &Path) -> Option<GradleRelease> {
    let properties = gradle
        .parent()?
        .join("gradle/wrapper/gradle-wrapper.properties");
    let text = std::fs::read_to_string(properties).ok()?;
    let url = text
        .lines()
        .find_map(|line| line.trim().strip_prefix("distributionUrl="))?;
    GradleRelease::from_distribution(url.rsplit('/').next()?)
}

/// What follows `prefix` on the lines of `stderr` that start with it, each
/// once, in order.
fn prefixed_lines<'a>(stderr: &'a str, prefix: &str) -> Vec<&'a str> {
    let mut seen = FxHashSet::default();
    stderr
        .lines()
        .filter_map(|line| line.trim().strip_prefix(prefix))
        .filter(|line| seen.insert(*line))
        .collect()
}

/// The generators the init script found with a protoc plugin whose
/// executable is missing, each as its task path and the plugins, from the
/// `vlie-native-codegen:` lines it writes to standard error.
fn missing_protoc_plugins(stderr: &str) -> Vec<&str> {
    let mut found: Vec<&str> = stderr
        .lines()
        .filter_map(|line| line.trim().strip_prefix("vlie-native-codegen: "))
        .collect();
    found.sort_unstable();
    found.dedup();
    found
}

/// The warnings the init script wrote about the build, as its
/// `vlie-warning:` lines on standard error say them, each once.
fn build_warnings(stderr: &str) -> Vec<&str> {
    prefixed_lines(stderr, "vlie-warning: ")
}

/// Merges `buildSrc`'s own project model into `raw`, if `<root>/buildSrc`
/// exists and looks like a real Gradle build.
///
/// Gradle auto-includes `buildSrc` as a separate, implicit composite build —
/// it is compiled and made available to the outer build's own classpath, but
/// it is never a member of `rootProject.allprojects`, so the init script's
/// walk above sees zero modules for it. Every `buildSrc/*.kt`/`.java` file
/// (a precompiled script plugin, a shared build-logic helper) then had no
/// classpath at all: `org.gradle.api.Project`, a version-catalog accessor
/// (`libs.someLib`, generated per-project by Gradle as `LibrariesForLibs`),
/// or any other Gradle API type reported unresolved, purely because the
/// module holding it was never modeled — not because its classpath was
/// filtered or incomplete. Fixed by invoking the very same model-extraction
/// init script a second time, with `buildSrc` itself as the invocation's
/// root (Gradle then resolves it as its own build, `gradleApi()` and
/// version-catalog accessors included, through the exact same lenient
/// `artifactView` this init script already uses for the outer build), and
/// splicing its modules/jars into the outer model — remapping every id and
/// path so the merged model reads as if `buildSrc` were an ordinary
/// subproject of the one being synced.
///
/// Best-effort: a `buildSrc` that fails to sync (a build script error, an
/// unusual layout) leaves the outer model exactly as it already was rather
/// than failing the whole sync over build tooling, not application code.
///
/// # Errors
///
/// An error that [`SyncError::ends_sync`], which fails the whole sync.
fn sync_and_merge_buildsrc(
    root: &Path,
    gradle: &Path,
    script: &InitScript,
    java_home: &str,
    options: &SyncOptions,
    raw: &mut ProjectConfig,
) -> Result<(), SyncError> {
    let buildsrc_dir = root.join("buildSrc");
    let has_build_script = buildsrc_dir.join("build.gradle").exists()
        || buildsrc_dir.join("build.gradle.kts").exists();
    if !has_build_script {
        return Ok(());
    }
    if super::ensure_workspace_trusted(&buildsrc_dir, options, "Gradle").is_err() {
        return Ok(());
    }
    let _buildsrc_lock = super::run::acquire_sync_lock(&buildsrc_dir)?;

    let mut args = script.model_args(wrapper_release(gradle));
    if options.offline {
        args.push("--offline".into());
    }
    // Only this run's output is read, so whatever an earlier run left is
    // removed first.
    let output_path = buildsrc_dir.join(SYNC_OUTPUT);
    std::fs::remove_file(&output_path).ok();
    match invoke_gradle(gradle, &args, &buildsrc_dir, java_home, options) {
        Ok(_) => {}
        Err(e) if e.ends_sync() => return Err(e),
        Err(_) => return Ok(()),
    }
    let Ok(file) = std::fs::File::open(&output_path) else {
        if options.verbose {
            options.report_warn("buildSrc produced no model; leaving its classpath unresolved");
        }
        return Ok(());
    };
    let parsed = super::model_file::read_model_with_scope(
        std::io::BufReader::new(file),
        ExtractionScope::Nested,
    );
    std::fs::remove_file(&output_path).ok();
    if let Ok(buildsrc_raw) = parsed {
        merge_buildsrc_model(root, raw, buildsrc_raw);
    }
    Ok(())
}

/// Splices `buildsrc_raw` — a `ProjectConfig` synced with `buildSrc` itself
/// as the invocation root — into `raw`, remapping every id and path so the
/// merged model reads as if `buildSrc` were an ordinary subproject of the
/// build being synced. Pulled out of [`sync_and_merge_buildsrc`] as a pure
/// function so the remapping itself — the part with real logic to get
/// wrong — is unit-testable without invoking Gradle.
fn merge_buildsrc_model(root: &Path, raw: &mut ProjectConfig, buildsrc_raw: ProjectConfig) {
    super::nested::merge_build(root, raw, buildsrc_raw, "buildSrc");
}

/// Drop the source roots of Gradle's own Kotlin DSL accessors from every
/// module: the `kotlin-dsl` plugin registers source sets of typed accessors
/// around Gradle's API, in `buildSrc`, an included build or any build-logic
/// project, which call internal Kotlin DSL runtime helpers no classpath this
/// sync resolves. They aren't project source, so analyzing them reported
/// thousands of false positives (K06004, K11003) nobody could fix, while
/// annotation processor output stays in scope (#495). They don't carry the
/// `generated` marker, so the exclusion keys on the path Gradle always
/// writes them to.
fn drop_kotlin_dsl_roots(config: &mut ProjectConfig) {
    let dsl = |path: &str| path.contains("generated-sources/kotlin-dsl");
    for module in &mut config.modules {
        module.source_roots.retain(|r| !dsl(&r.path));
        for compilation in &mut module.compilations {
            compilation.source_roots.retain(|r| !dsl(r));
        }
    }
}

/// Drop the class names a `compilerArgs` list holds: Gradle runs javac
/// through `JavaCompiler.getTask`, in process or in a worker, and hands it
/// the arguments as options, which rejects a class name there, so no
/// operand reaches javac's annotation processing. A compile forked to a
/// `forkOptions.executable` runs javac's command line instead
/// (`CommandLineJavaCompiler`), where a class name is an operand, so its
/// arguments stay as the build wrote them.
fn drop_javac_operands(config: &mut ProjectConfig) {
    for module in &mut config.modules {
        if let Some(compiler) = &mut module.compiler
            && !compiler.java_compiler_command_line
        {
            let args = std::mem::take(&mut compiler.java_compiler_args);
            compiler.java_compiler_args = super::maven::drop_operands(args);
        }
        for compilation in &mut module.compilations {
            if compilation.java_compiler_command_line {
                continue;
            }
            if let Some(args) = compilation.java_compiler_args.take() {
                compilation.java_compiler_args = Some(super::maven::drop_operands(args));
            }
        }
    }
}

/// Give a compilation at source level 8 or older, with no `--release` and no
/// toolchain, the JDK 8 platform a build at that level compiles on.
///
/// Such a compilation records the JVM Gradle runs on, which a wrapper's
/// supported range can push above 8. A platform above 8 lacks `javax.annotation`
/// and the other Java EE packages JDK 11 removed, so code that compiles on JDK 8
/// reports them unresolved. Only a compilation that carries the Gradle JVM
/// changes, and only when a JDK 8 is installed; one the build points at a
/// toolchain or a forked javac keeps its own home.
fn pin_legacy_source_platform(config: &mut ProjectConfig, gradle_jvm: &str, installed: &[PathBuf]) {
    if jdk_feature_version(Path::new(gradle_jvm)).is_none_or(|feature| feature <= 8) {
        return;
    }
    let Some(java8) = installed
        .iter()
        .filter(|home| jdk_feature_version(home) == Some(8))
        .min()
    else {
        return;
    };
    let java8 = java8.to_string_lossy();
    for compilation in config
        .modules
        .iter_mut()
        .flat_map(|module| &mut module.compilations)
    {
        let legacy_source = compilation.java_release.is_none()
            && compilation.java_source.is_some_and(|source| source <= 8);
        if legacy_source && compilation.java_home.as_deref() == Some(gradle_jvm) {
            compilation.java_home = Some(java8.to_string());
        }
    }
}

/// The bundled init script written to a directory of one sync's own, which
/// is removed when the value is dropped.
pub struct InitScript {
    dir: PathBuf,
    path: PathBuf,
}

impl InitScript {
    /// The script's path, to pass Gradle as `--init-script`.
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn registry(&self) -> PathBuf {
        self.dir.join("daemon")
    }

    fn registry_option(&self) -> PathBuf {
        let mut option = std::ffi::OsString::from("-Dorg.gradle.daemon.registry.base=");
        option.push(self.registry());
        option.into()
    }

    fn model_args(&self, release: Option<GradleRelease>) -> Vec<PathBuf> {
        let mut args = vec![
            "--init-script".into(),
            self.path.clone(),
            "vlieProjectModel".into(),
            "--quiet".into(),
            self.registry_option(),
        ];
        args.extend(model_task_options(release));
        args
    }
}

impl Drop for InitScript {
    fn drop(&mut self) {
        // Nothing reads the script once the sync ends; a directory left
        // behind is only clutter in the temp directory.
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Bundled Gradle init script that extracts the project model.
///
/// This script is shipped with the vlie binary and invoked via
/// `gradle --init-script <init_script> vlieProjectModel`. Each call writes it
/// to a directory named by the process and a counter, because syncs that run
/// at once, from one process or from binaries of different versions, would
/// otherwise overwrite each other's script at one shared path.
pub fn bundled_gradle_init_script() -> Result<InitScript, SyncError> {
    let init_script = include_str!("gradle/vlie-gradle-init.gradle");

    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("vlie-gradle-init-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let script = InitScript {
        path: dir.join("vlie-gradle-init.gradle"),
        dir,
    };
    let init_script = init_script.replace(
        "@SCHEMA@",
        &super::config::PROJECT_CONFIG_VERSION.to_string(),
    );
    std::fs::write(&script.path, init_script)?;
    Ok(script)
}

/// Run Gradle once with an explicit `JAVA_HOME`, for at most the sync's
/// timeout.
///
/// # Errors
///
/// What [`tool::run`] gives.
fn invoke_gradle(
    gradle: &Path,
    args: &[PathBuf],
    root: &Path,
    java_home: &str,
    options: &SyncOptions,
) -> Result<std::process::Output, SyncError> {
    let mut cmd = Command::new(gradle);
    cmd.args(args).current_dir(root);
    for (name, value) in &options.settings.gradle.properties {
        cmd.arg(format!("-P{name}={value}"));
    }
    for script in &options.settings.gradle.init_scripts {
        cmd.arg("--init-script")
            .arg(options.init_script_path(script));
    }
    if java_home.is_empty() {
        cmd.env_remove("JAVA_HOME");
    } else {
        cmd.env("JAVA_HOME", java_home);
    }
    // Only the run that compiles captures; the init script reads the
    // environment (ADR-0592).
    if let Some(kit) = &options.capture
        && args.iter().any(|a| a.as_os_str() == "vlieGenerate")
    {
        kit.apply(&mut cmd);
    }
    if let Some(home) = super::process::fallback_gradle_user_home() {
        cmd.env("GRADLE_USER_HOME", home);
    }
    // Parallel fixtures must not contend for the user's Gradle journal or
    // leave a daemon running after the temporary project is removed. Each
    // short-lived JVM runs one small build, so stop at the first JIT tier.
    #[cfg(test)]
    cmd.env("GRADLE_USER_HOME", options.project_dir.join(".gradle-home"))
        .args([
            "--no-daemon",
            "--max-workers=1",
            "-Dorg.gradle.jvmargs=-Xmx512m -XX:TieredStopAtLevel=1",
        ]);

    if options.verbose {
        options.report_info(&format!(
            "Invoking Gradle: {} {:?}",
            gradle.display(),
            cmd.get_args()
        ));
    }
    tool::run(&mut cmd, BuildTool::Gradle, options)
}

/// The installed JDK a Gradle failure says to run on instead: the smallest
/// at least the version a build requires, or — when Gradle can't read the
/// current JVM's class files — the newest installed JDK inside the wrapper
/// release's supported range when known (REQ-0996), else the newest below the
/// unreadable JVM. `None` when the failure says neither.
fn fitting_java_home(
    stderr: &str,
    release: Option<GradleRelease>,
    java_home: &str,
    installed: &[PathBuf],
    options: &SyncOptions,
) -> Option<PathBuf> {
    let (home, why) = if let Some(required) = required_jvm_major(stderr) {
        (
            java_home_at_least(installed, required)?,
            format!("needs JVM {required}"),
        )
    } else {
        let unreadable = unsupported_class_major(stderr)?;
        if let Some(supported) =
            release.and_then(|rel| supported_java_home(rel, java_home, installed, options))
        {
            return Some(supported);
        }
        // Class file major version 69 is Java 25.
        let java = unreadable.checked_sub(44)?;
        (
            java_home_below(installed, java)?,
            format!("can't run on Java {java}"),
        )
    };
    if options.verbose {
        options.report_info(&format!("Gradle {why}; retrying with {}", home.display()));
    }
    Some(home)
}

/// The newest installed JDK `release` runs on, where Gradle ran on
/// `java_home`, a JVM outside that range; `None` where `java_home` is in the
/// range or isn't a JDK, or no installed JDK is in it.
fn supported_java_home(
    release: GradleRelease,
    java_home: &str,
    installed: &[PathBuf],
    options: &SyncOptions,
) -> Option<PathBuf> {
    let running = release.running_java();
    let used = jdk_feature_version(Path::new(java_home))?;
    if running.contains(&used) {
        return None;
    }
    let (_, home) = installed
        .iter()
        .filter_map(|path| jdk_feature_version(path).map(|v| (v, path)))
        .filter(|(v, _)| running.contains(v))
        .max()?;
    if options.verbose {
        options.report_info(&format!(
            "Gradle {}.{} doesn't run on Java {used}; retrying with {}",
            release.major,
            release.minor,
            home.display()
        ));
    }
    Some(home.clone())
}

/// The class file major version a Gradle failure says it can't read, as in
/// `Unsupported class file major version 69`.
fn unsupported_class_major(stderr: &str) -> Option<u32> {
    let rest = stderr
        .split_once("Unsupported class file major version ")?
        .1;
    rest.chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .ok()
}

/// The newest installed JDK whose major version is below `major`.
fn java_home_below(installed: &[PathBuf], major: u32) -> Option<PathBuf> {
    installed
        .iter()
        .filter_map(|path| jdk_feature_version(path).map(|v| (v, path.clone())))
        .filter(|(v, _)| *v < major)
        .max()
        .map(|(_, path)| path)
}

/// The JVM major version a Gradle failure says it needs, if it says so.
///
/// Gradle's message is stable and explicit: `Dependency requires at least JVM
/// runtime version 25. This build uses a Java 21 JVM.` Matching on it is
/// narrower than guessing from the failure class, and a message that does not
/// say this yields `None` rather than a speculative retry.
fn required_jvm_major(stderr: &str) -> Option<u32> {
    let marker = "requires at least JVM runtime version ";
    let rest = stderr.split_once(marker)?.1;
    rest.chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .ok()
}

/// An installed JDK whose major version is at least `major`, smallest first.
///
/// Smallest sufficient rather than newest available: a build asking for 25 is
/// likelier to work on 25 than on whatever is newest, and the pinned default
/// exists precisely because bleeding-edge JDKs break older Gradle versions.
fn java_home_at_least(installed: &[PathBuf], major: u32) -> Option<PathBuf> {
    let mut candidates: Vec<(u32, PathBuf)> = installed
        .iter()
        .filter_map(|path| jdk_feature_version(path).map(|v| (v, path.clone())))
        .filter(|(v, _)| *v >= major)
        .collect();
    candidates.sort();
    candidates.into_iter().next().map(|(_, path)| path)
}

/// Every distinct local JDK home available to Gradle's retry and toolchains.
fn discover_java_installations() -> Vec<PathBuf> {
    use vlie_common::jdk;

    let mut roots = jdk::system_install_roots(&jdk::unix_install_roots(), &jdk::program_files());
    roots.extend(managed_java_roots(dirs::home_dir().as_deref(), |name| {
        std::env::var_os(name)
    }));
    let explicit = std::env::var_os("JAVA_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    let on_path = std::env::var_os("PATH")
        .as_deref()
        .and_then(jdk::java_home_on_path);
    discover_java_installations_under(&roots, explicit.into_iter().chain(on_path))
}

/// Installation directories owned by mise and SDKMAN.
fn managed_java_roots(
    home: Option<&Path>,
    var: impl Fn(&str) -> Option<std::ffi::OsString>,
) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(mise) = retry::mise_data_dir_from(home, &var) {
        roots.push(mise.join("installs/java"));
    }
    if let Some(home) = home {
        roots.push(home.join(".sdkman/candidates/java"));
    }
    if let Some(sdkman) = var("SDKMAN_DIR").filter(|value| !value.is_empty()) {
        roots.push(PathBuf::from(sdkman).join("candidates/java"));
    }
    roots
}

/// Enumerate direct homes and installation directories, including macOS
/// bundles. Canonicalize aliases and sort by feature version and path.
fn discover_java_installations_under(
    roots: &[PathBuf],
    homes: impl IntoIterator<Item = PathBuf>,
) -> Vec<PathBuf> {
    let entries = roots.iter().flat_map(|root| {
        if let Some(home) = java_installation_at(root) {
            return vec![home];
        }
        std::fs::read_dir(root)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| java_installation_at(&entry.path()))
            .collect()
    });
    let mut seen = FxHashSet::default();
    let mut paths: Vec<_> = homes
        .into_iter()
        .filter_map(|home| java_installation_at(&home))
        .chain(entries)
        .filter_map(|home| home.canonicalize().ok())
        // Gradle's start script cannot use a home with a verbatim prefix.
        .map(|home| crate::trust::strip_verbatim_prefix(&home))
        .filter(|home| seen.insert(home.clone()))
        .collect();
    paths.sort_by_cached_key(|home| (jdk_feature_version(home), home.clone()));
    paths
}

/// A JDK installation can be a plain home or a macOS bundle. Resolve
/// Java 8's nested JRE to its compiler home and reject launcher-only homes.
fn java_installation_at(entry: &Path) -> Option<PathBuf> {
    vlie_common::jdk::home_candidates(entry)
        .iter()
        .filter_map(|home| super::jdk::versioned_jdk_home(home))
        .find(|home| home.join("bin/java").is_file() || home.join("bin/java.exe").is_file())
}

/// Find Gradle executable (wrapper or system).
/// The Gradle that runs the build at `root`: the wrapper in `root` or, for a
/// build nested in the project at `project`, in the nearest directory
/// between them, because the outer build runs an included build with its
/// own Gradle, and else the `gradle` on `PATH`. elasticsearch's
/// `build-tools-internal` has no wrapper, and the `PATH` Gradle, newer
/// than the 9.7.1 the repository pins, failed its dependency verification.
fn find_gradle(root: &Path, options: &SyncOptions) -> Result<PathBuf, SyncError> {
    let project = super::build_inputs::resolved(&options.project_dir);
    let root = super::build_inputs::resolved(root);
    if let Some(wrapper) = wrapper_in(&root)? {
        return Ok(wrapper);
    }
    if super::ensure_workspace_trusted(&project, options, "Gradle").is_ok() {
        for dir in root
            .ancestors()
            .skip(1)
            .take_while(|d| d.starts_with(&project))
        {
            if !crate::trust::has_nested_vcs_root(dir, &project)
                && let Some(wrapper) = wrapper_in(dir)?
            {
                return Ok(wrapper);
            }
        }
    }
    tool::find_system_tool(crate::BuildSystem::Gradle).ok_or(SyncError::NoGradle)
}

/// The Gradle wrapper in `dir`, if it has one, made executable where it
/// isn't (REQ-1139).
fn wrapper_in(dir: &Path) -> Result<Option<PathBuf>, SyncError> {
    if let Some(wrapper) = tool::find_wrapper(dir, crate::BuildSystem::Gradle)? {
        tool::ensure_executable(&wrapper)?;
        return Ok(Some(wrapper));
    }
    Ok(None)
}

#[cfg(test)]
#[cfg(unix)]
mod failure_tests;

#[cfg(test)]
mod kmp_export_tests;
#[cfg(test)]
mod output_tests;
#[cfg(test)]
mod resolution_tests;

#[cfg(test)]
mod tests {
    use super::super::config::{
        ClasspathItem, CompilationConfig, DependencyConfig, DependencyRef, ModuleConfig,
        ModuleDepConfig, SourceRootConfig,
    };
    use vlie_common::testing::lacks;

    use super::*;

    /// A file dependency `main` and `test` both compile against, as
    /// `gradleApi()` or `files(..)` is, reaches `test`'s classpath too, not
    /// only the scope of the source set that pooled it first. byte-buddy's
    /// Gradle plugin tests lost the Gradle API and byte-buddy that way.
    ///
    /// Runs the real init script, so it needs `gradle` on `PATH`.
    #[test]
    fn a_file_dependency_reaches_every_source_set_that_compiles_against_it() {
        if lacks("gradle on PATH", which::which("gradle").is_ok()) {
            return;
        }
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let write = |p: &str, text: &str| {
            let path = root.join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write("settings.gradle", "rootProject.name = 'p'\n");
        write(
            "build.gradle",
            "plugins { id 'java' }\ndependencies { implementation files('libs/a.jar') }\n",
        );
        write("libs/a.jar", "");
        write("src/main/java/p/A.java", "package p; class A {}\n");
        write("src/test/java/p/ATest.java", "package p; class ATest {}\n");

        let mut options = SyncOptions::new(root.clone());
        options.offline = true;
        let config = sync_gradle(&root, &options).unwrap();

        let module = &config.modules[0];
        let jar = root.join("libs/a.jar");
        for name in ["main", "test"] {
            let compilation = module
                .effective_compilations()
                .into_iter()
                .find(|c| c.name == name)
                .unwrap();
            assert!(
                module
                    .compilation_archives(&config, &compilation)
                    .contains(&jar),
                "{name} lacks {}: {:?}",
                jar.display(),
                module.compilation_archives(&config, &compilation)
            );
        }
    }

    /// The `demoTests` compilation of a
    /// one-project build whose `build.gradle` is `build` and whose `main` and
    /// `demoTests` source sets have a class each, plus those of the extra
    /// `files` given as `(path, text)`.
    fn sync_demo_tests(build: &str, files: &[(&str, &str)]) -> CompilationConfig {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let write = |p: &str, text: &str| {
            let path = root.join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write("settings.gradle", "rootProject.name = 'p'\n");
        write("build.gradle", build);
        write("libs/a.jar", "");
        write("src/main/java/p/A.java", "package p; public class A {}\n");
        write("src/demo/java/d/D.java", "package d; class D { p.A a; }\n");
        for (path, text) in files {
            write(path, text);
        }
        let mut options = SyncOptions::new(root.clone());
        options.offline = true;
        let config = sync_gradle(&root, &options).unwrap();
        let module = &config.modules[0];
        module
            .effective_compilations()
            .into_iter()
            .find(|c| c.name == "demoTests")
            .unwrap()
    }

    /// The build file of a `demoTests` suite on `src/demo/java` with the
    /// given `dependencies` and `extra` configuration.
    fn demo_suite_build(plugins: &str, dependencies: &str, extra: &str) -> String {
        format!(
            "plugins {{ id 'java'; id 'jvm-test-suite'; {plugins} }}\n\
             dependencies {{ implementation files('libs/a.jar') }}\n\
             // The suite's default test framework has no repository to come from.\n\
             configurations.configureEach {{ exclude group: 'org.junit.jupiter' }}\n\
             testing {{ suites {{ demoTests(JvmTestSuite) {{\n\
               dependencies {{ {dependencies} }}\n\
               sources {{ java {{ srcDir('src/demo/java') }} }}\n\
             }} }} }}\n{extra}\n"
        )
    }

    /// A test suite that declares `implementation(project(project.path))`
    /// depends on the project's `main`, as junit-pioneer's `demoTests` does,
    /// though the suite's compile classpath can't be read. Needs `gradle` on
    /// `PATH`, as the tests above do.
    #[test]
    fn a_suite_on_its_own_project_depends_on_main_without_a_readable_classpath() {
        if lacks("gradle on PATH", which::which("gradle").is_ok()) {
            return;
        }
        let build = demo_suite_build(
            "",
            "implementation(project(project.path))",
            "tasks.named('compileDemoTestsJava') {\n\
               classpath = files({ throw new IllegalStateException('unreadable') })\n\
             }",
        );
        let demo = sync_demo_tests(&build, &[]);
        assert_eq!(demo.depends_on, ["main"]);
    }

    /// A suite on its own project whose project jar isn't built, which
    /// fails an artifact transform that reads that jar, still reads the jars
    /// that do resolve, in addition to depending on `main`.
    #[test]
    fn a_suite_on_its_own_unbuilt_project_reads_the_jars_that_resolve() {
        if lacks("gradle on PATH", which::which("gradle").is_ok()) {
            return;
        }
        let build = demo_suite_build(
            "",
            "implementation(project(project.path)); implementation files('libs/a.jar')",
            "import org.gradle.api.artifacts.transform.*\n\
             abstract class ReadsJar implements TransformAction<TransformParameters.None> {\n\
               @InputArtifact abstract Provider<FileSystemLocation> getInput()\n\
               void transform(TransformOutputs outputs) {\n\
                 if (!input.get().asFile.isFile()) throw new IllegalStateException('unbuilt')\n\
                 outputs.file(input)\n\
               }\n\
             }\n\
             def type = Attribute.of('artifactType', String)\n\
             dependencies { registerTransform(ReadsJar) {\n\
               from.attribute(type, 'jar'); to.attribute(type, 'read-jar')\n\
             } }\n\
             configurations.demoTestsCompileClasspath.attributes {\n\
               attribute(LibraryElements.LIBRARY_ELEMENTS_ATTRIBUTE,\n\
                 objects.named(LibraryElements, LibraryElements.JAR))\n\
               attribute(type, 'read-jar')\n\
             }",
        );
        let demo = sync_demo_tests(&build, &[]);
        assert_eq!(demo.depends_on, ["main"]);
        assert!(has_archive(&demo), "{:?}", demo.classpath);
    }

    /// A module that can't be resolved leaves a suite the jars that can.
    #[test]
    fn a_suite_with_an_unresolvable_module_reads_the_jars_that_resolve() {
        if lacks("gradle on PATH", which::which("gradle").is_ok()) {
            return;
        }
        let build = demo_suite_build(
            "",
            "implementation(project(project.path)); implementation files('libs/a.jar'); \
             implementation 'no.such:module:1.0'",
            "",
        );
        let demo = sync_demo_tests(&build, &[]);
        assert_eq!(demo.depends_on, ["main"]);
        assert!(has_archive(&demo), "{:?}", demo.classpath);
    }

    /// `test`, and a source set that adds `main`'s output to its classpath
    /// with `+=`, declare no dependency on their own project. One
    /// unresolvable dependency leaves them `main`, on their ordered
    /// classpath too.
    #[test]
    fn an_unresolvable_dependency_keeps_main_on_the_classpath() {
        if lacks("gradle on PATH", which::which("gradle").is_ok()) {
            return;
        }
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let write = |p: &str, text: &str| {
            let path = root.join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write("settings.gradle", "rootProject.name = 'p'\n");
        write(
            "build.gradle",
            "plugins { id 'java' }\n\
             sourceSets { extra { compileClasspath += sourceSets.main.output } }\n\
             dependencies {\n\
               testImplementation 'no.such:module:1.0'\n\
               extraImplementation 'no.such:module:1.0'\n\
             }\n",
        );
        write("src/main/java/p/A.java", "package p; public class A {}\n");
        write(
            "src/test/java/p/ATest.java",
            "package p; class ATest { A a; }\n",
        );
        write("src/extra/java/p/E.java", "package p; class E { A a; }\n");
        let mut options = SyncOptions::new(root.clone());
        options.offline = true;
        let config = sync_gradle(&root, &options).unwrap();

        let compilations = config.modules[0].effective_compilations();
        for name in ["test", "extra"] {
            let compilation = compilations.iter().find(|c| c.name == name).unwrap();
            assert_eq!(compilation.depends_on, ["main"], "{name}");
            assert!(
                compilation.classpath.iter().any(|item| matches!(
                    item,
                    ClasspathItem::Compilation { compilation, .. } if compilation == "main"
                )),
                "{name}: {:?}",
                compilation.classpath
            );
        }
    }

    fn has_archive(compilation: &CompilationConfig) -> bool {
        compilation
            .classpath
            .iter()
            .any(|item| matches!(item, ClasspathItem::Archive { .. }))
    }

    /// `apiElements` and `runtimeElements` are variants of `main`, and an
    /// attribute that repeats its usage selects it; the test fixtures'
    /// variants are `testFixtures`. A custom configuration or a
    /// documentation variant is neither. No suite's classpath can be read.
    ///
    /// One build holds a suite per declaration, because each sync runs a
    /// cold Gradle and one sync per case outlasts the test time limit.
    #[test]
    fn a_suite_on_a_variant_of_its_own_project_depends_on_its_compilation() {
        if lacks("gradle on PATH", which::which("gradle").is_ok()) {
            return;
        }
        let target = |name: &str| format!("targetConfiguration = '{name}'");
        let attribute = |key: &str, kind: &str, value: &str| {
            format!("attributes {{ attribute({kind}.{key}, objects.named({kind}, '{value}')) }}")
        };
        let cases: [(&str, String, &[&str]); 6] = [
            ("api", target("apiElements"), &["main"]),
            ("runtime", target("runtimeElements"), &["main"]),
            (
                "fixtures",
                target("testFixturesApiElements"),
                &["testFixtures"],
            ),
            (
                "usage",
                attribute("USAGE_ATTRIBUTE", "Usage", "java-api"),
                &["main"],
            ),
            ("custom", target("custom"), &[]),
            (
                "docs",
                attribute("CATEGORY_ATTRIBUTE", "Category", "documentation"),
                &[],
            ),
        ];

        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let write = |p: &str, text: &str| {
            let path = root.join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        let suites: String = cases
            .iter()
            .map(|(suite, configure, _)| {
                format!(
                    "{suite}(JvmTestSuite) {{\n\
                       dependencies {{ implementation(project(project.path)) {{ {configure} }} }}\n\
                       sources {{ java {{ srcDir('src/{suite}/java') }} }}\n\
                       targets.configureEach {{\n\
                         tasks.named(sources.compileJavaTaskName) {{\n\
                           classpath = files({{ throw new IllegalStateException('unreadable') }})\n\
                         }}\n\
                       }}\n\
                     }}\n"
                )
            })
            .collect();
        write("settings.gradle", "rootProject.name = 'p'\n");
        write(
            "build.gradle",
            &format!(
                "plugins {{ id 'java'; id 'jvm-test-suite'; id 'java-test-fixtures' }}\n\
                 // A suite's default test framework has no repository to come from.\n\
                 configurations.configureEach {{ exclude group: 'org.junit.jupiter' }}\n\
                 configurations {{ custom {{ canBeResolved = false }} }}\n\
                 testing {{ suites {{\n{suites}}} }}\n"
            ),
        );
        write("src/main/java/p/A.java", "package p; public class A {}\n");
        write(
            "src/testFixtures/java/f/F.java",
            "package f; public class F {}\n",
        );
        for (suite, _, _) in &cases {
            write(
                &format!("src/{suite}/java/d/D.java"),
                "package d; class D { p.A a; }\n",
            );
        }
        let mut options = SyncOptions::new(root.clone());
        options.offline = true;
        let config = sync_gradle(&root, &options).unwrap();

        let compilations = config.modules[0].effective_compilations();
        for (suite, configure, expected) in &cases {
            let compilation = compilations.iter().find(|c| c.name == *suite).unwrap();
            assert_eq!(compilation.depends_on, *expected, "{suite}: {configure}");
        }
    }

    /// A suite on `testFixtures(project())` depends on the project's
    /// `testFixtures` compilation, not on `main`, though its classpath can't
    /// be read.
    #[test]
    fn a_suite_on_its_own_test_fixtures_depends_on_them() {
        if lacks("gradle on PATH", which::which("gradle").is_ok()) {
            return;
        }
        let build = demo_suite_build(
            "id 'java-test-fixtures'",
            "implementation(testFixtures(project()))",
            "tasks.named('compileDemoTestsJava') {\n\
               classpath = files({ throw new IllegalStateException('unreadable') })\n\
             }",
        );
        let demo = sync_demo_tests(
            &build,
            &[(
                "src/testFixtures/java/f/F.java",
                "package f; public class F {}\n",
            )],
        );
        assert_eq!(demo.depends_on, ["testFixtures"]);
    }

    /// REQ-8661, REQ-1129: a dependency Gradle cannot resolve is reported once
    /// for its module, naming the coordinate and the source sets it affects,
    /// while the module's other dependencies and the healthy modules keep
    /// theirs, and the model is incomplete. A build that resolves everything
    /// reports nothing.
    ///
    /// Runs the real init script, so it needs `gradle` on `PATH`.
    #[test]
    fn an_unresolvable_dependency_is_reported_once_per_module_and_the_rest_resolves() {
        if lacks("gradle on PATH", which::which("gradle").is_ok()) {
            return;
        }
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let write = |p: &str, text: &str| {
            let path = root.join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write(
            "settings.gradle",
            "rootProject.name = 'p'\ninclude 'healthy', 'broken'\n",
        );
        for name in ["healthy", "broken"] {
            write(
                &format!("{name}/src/main/java/p/A.java"),
                "package p; class A {}\n",
            );
            write(
                &format!("{name}/src/test/java/p/ATest.java"),
                "package p; class ATest {}\n",
            );
            write(&format!("{name}/libs/a.jar"), "");
        }
        let build = |extra: &str| {
            format!(
                "plugins {{ id 'java' }}\nrepositories {{ maven {{ url = uri('{}') }} }}\n\
                 dependencies {{ implementation files('libs/a.jar')\n{extra} }}\n",
                root.join("no-repository").display()
            )
        };
        write("healthy/build.gradle", &build(""));
        write(
            "broken/build.gradle",
            &build(
                "implementation 'org.missing:lib:1.0'\ntestImplementation 'org.missing:other:2.0'",
            ),
        );

        let mut options = SyncOptions::new(root.clone());
        options.offline = true;
        let config = sync_gradle(&root, &options).unwrap();

        assert!(!config.is_complete());
        assert_eq!(config.failed_builds.len(), 1, "{:?}", config.failed_builds);
        let report = &config.failed_builds[0];
        assert_eq!(report.path, ".");
        let lines: Vec<&str> = report.error.lines().collect();
        assert_eq!(lines.len(), 1, "one warning per module: {lines:?}");
        assert!(lines[0].starts_with("module :broken:"), "{}", lines[0]);
        assert_eq!(
            lines[0].matches("org.missing:lib:1.0 (").count(),
            1,
            "{}",
            lines[0]
        );
        assert!(
            lines[0].contains("org.missing:lib:1.0 (main, test"),
            "{}",
            lines[0]
        );
        assert!(
            lines[0].contains("org.missing:other:2.0 (test"),
            "{}",
            lines[0]
        );

        let jar = root.join("healthy/libs/a.jar");
        for id in [":healthy", ":broken"] {
            let module = config.modules.iter().find(|m| m.id == id).unwrap();
            let main = module
                .effective_compilations()
                .into_iter()
                .find(|c| c.name == "main")
                .unwrap();
            let jar = if id == ":healthy" {
                jar.clone()
            } else {
                root.join("broken/libs/a.jar")
            };
            assert!(
                module.compilation_archives(&config, &main).contains(&jar),
                "{id} lost {}",
                jar.display()
            );
        }
        let broken = config.modules.iter().find(|m| m.id == ":broken").unwrap();
        let test = broken
            .compilations
            .iter()
            .find(|c| c.name == "test")
            .unwrap();
        assert_eq!(test.depends_on, ["main"], "{test:?}");
    }

    /// A compile task whose classpath the build sets, as caffeine compiles
    /// its generated `codeGen` set against `main`'s output and runtime
    /// classpath, gives its compilation that classpath: the jars and the
    /// `main` compilation, not its own empty configuration's. Needs `gradle`
    /// on `PATH`, as the tests above do.
    #[test]
    fn a_compile_tasks_own_classpath_is_its_compilations() {
        if lacks("gradle on PATH", which::which("gradle").is_ok()) {
            return;
        }
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let write = |p: &str, text: &str| {
            let path = root.join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write("settings.gradle", "rootProject.name = 'p'\n");
        write(
            "build.gradle",
            "plugins { id 'java' }\n\
             dependencies { implementation files('libs/a.jar') }\n\
             sourceSets { gen }\n\
             tasks.named('compileGenJava') {\n\
               classpath = files(sourceSets.main.runtimeClasspath, sourceSets.main.output)\n\
             }\n",
        );
        write("libs/a.jar", "");
        write("src/main/java/p/A.java", "package p; class A {}\n");
        write("src/gen/java/p/G.java", "package p; class G {}\n");
        // The classes directory exists once `main` is built, as a sync after a
        // build finds it.
        std::fs::create_dir_all(root.join("build/classes/java/main")).unwrap();

        let mut options = SyncOptions::new(root.clone());
        options.offline = true;
        let config = sync_gradle(&root, &options).unwrap();

        let module = &config.modules[0];
        let generated = module
            .effective_compilations()
            .into_iter()
            .find(|c| c.name == "gen")
            .unwrap();
        assert_eq!(generated.depends_on, ["main"]);
        assert!(
            module
                .compilation_archives(&config, &generated)
                .contains(&root.join("libs/a.jar")),
            "{:?}",
            module.compilation_archives(&config, &generated)
        );
        // REQ-9995: the order javac gets, `main`'s output first, as
        // `main.runtimeClasspath` starts with it. REQ-9985: the JDK the task
        // compiles with.
        let main_at = generated.classpath.iter().position(|item| {
            matches!(item, ClasspathItem::Compilation { module, compilation }
                if module == ":" && compilation == "main")
        });
        let jar_at = generated.classpath.iter().position(|item| {
            matches!(item, ClasspathItem::Archive { index }
                if config.jar_pool[*index].path == root.join("libs/a.jar").to_string_lossy())
        });
        assert!(
            matches!((main_at, jar_at), (Some(m), Some(j)) if m < j),
            "{:?}",
            generated.classpath
        );
        assert!(
            generated
                .java_home
                .as_deref()
                .is_some_and(|home| Path::new(home).join("bin").is_dir()),
            "{:?}",
            generated.java_home
        );
    }

    /// The javac arguments a compile task's argument providers add reach the
    /// compilation, as elasticsearch's `--patch-module java.base=<stub>`
    /// does, after the task's own arguments and before the `-target` and the
    /// processing option `vlieJavacArgs` adds. Needs `gradle` on `PATH`, as
    /// the tests above do.
    #[test]
    fn a_compile_tasks_provider_arguments_reach_its_compilation() {
        if lacks("gradle on PATH", which::which("gradle").is_ok()) {
            return;
        }
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let write = |p: &str, text: &str| {
            let path = root.join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write("settings.gradle", "rootProject.name = 'p'\n");
        write(
            "build.gradle",
            "plugins { id 'java' }\n\
             tasks.named('compileJava') {\n\
               options.compilerArgs << '-Xlint:all' << '-Xplugin:ErrorProne -Xep:NullAway:ERROR'\n\
               options.compilerArgumentProviders.add({ ['--patch-module', 'java.base=/x.jar'] } as org.gradle.process.CommandLineArgumentProvider)\n\
             }\n",
        );
        write("src/main/java/p/A.java", "package p; class A {}\n");

        let mut options = SyncOptions::new(root.clone());
        options.offline = true;
        let config = sync_gradle(&root, &options).unwrap();
        let main = config.modules[0]
            .compilations
            .iter()
            .find(|c| c.name == "main")
            .unwrap();
        // The target is the JDK Gradle runs on, so only its option is fixed.
        let args = main.java_compiler_args.as_deref().unwrap();
        assert_eq!(
            [&args[..5], &args[6..]].concat(),
            [
                "-Xlint:all",
                "-Xplugin:ErrorProne -Xep:NullAway:ERROR",
                "--patch-module",
                "java.base=/x.jar",
                "-target",
                "-proc:none"
            ],
            "{args:?}"
        );
    }

    /// REQ-9985: a task forked to another JDK's `javac` compiles with that
    /// JDK, as a Gradle 6.5 build on JDK 14 forks JDK 8 for source 1.6, and
    /// an unforked task with the JVM running Gradle, whatever `JAVA_HOME`
    /// says. The sync never runs the compile, so the forked JDK need only
    /// hold the executable.
    #[test]
    fn a_compile_tasks_jdk_is_its_fork_executables_or_gradles_own() {
        if lacks("gradle on PATH", which::which("gradle").is_ok()) {
            return;
        }
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let write = |p: &str, text: &str| {
            let path = root.join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        let forked = root.join("jdk8");
        write("jdk8/bin/javac", "");
        write("settings.gradle", "rootProject.name = 'p'\n");
        write(
            "build.gradle",
            &format!(
                "plugins {{ id 'java' }}\n\
                 tasks.named('compileTestJava') {{\n\
                   options.fork = true\n\
                   options.forkOptions.executable = '{}'\n\
                 }}\n",
                forked.join("bin/javac").display()
            ),
        );
        write("src/main/java/p/A.java", "package p; class A {}\n");
        write("src/test/java/p/ATest.java", "package p; class ATest {}\n");

        let mut options = SyncOptions::new(root.clone());
        options.offline = true;
        let config = sync_gradle(&root, &options).unwrap();
        let home = |name: &str| {
            config.modules[0]
                .compilations
                .iter()
                .find(|c| c.name == name)
                .and_then(|c| c.java_home.clone())
                .map(PathBuf::from)
        };
        assert_eq!(home("test"), Some(forked));
        let running = home("main").unwrap();
        assert!(running.join("bin/javac").is_file(), "{running:?}");
        assert_ne!(running.file_name(), Some("jre".as_ref()));
    }

    /// Syncs a producer and a consumer that both use the Kotlin plugin's model
    /// shape, and returns the classpath of each consumer source set. The
    /// producer's `producer_targets` script decides which compilations exist.
    ///
    /// Every producer variant is a consumable configuration carrying its own
    /// jar, and each consumer classpath configuration asks for one variant, as
    /// Gradle's variant selection does.
    fn kmp_consumer_classpaths(
        producer_targets: &str,
        consumer_targets: &str,
        consumer_configurations: &[&str],
    ) -> Vec<(String, Vec<ClasspathItem>)> {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        for module in ["producer", "consumer"] {
            std::fs::create_dir_all(root.join(module).join("src/commonMain/kotlin")).unwrap();
        }
        std::fs::write(
            root.join("settings.gradle"),
            "rootProject.name = 'kmp'\ninclude ':producer', ':consumer'",
        )
        .unwrap();
        let prelude = r#"
            def source = { n, parents ->
                new Expando(name:n, dependsOn:parents,
                    kotlin:new Expando(srcDirs:[file("src/$n/kotlin")]))
            }
            def variant = Attribute.of('vlie.variant', String)
        "#;
        let producer_variants = r#"
            ['metadata', 'jvm', 'android'].each { v ->
                def jar = tasks.register("${v}Jar", Jar) {
                    archiveFileName = "producer-${v}.jar"
                    destinationDirectory = layout.buildDirectory.dir('libs')
                }
                configurations.create("${v}Elements") {
                    canBeConsumed = true
                    canBeResolved = false
                    attributes.attribute(variant, v)
                    outgoing.artifact(jar)
                }
            }
        "#;
        std::fs::write(
            root.join("producer/build.gradle"),
            format!("{prelude}{producer_variants}{producer_targets}"),
        )
        .unwrap();
        let consumer_variants: String = consumer_configurations
            .iter()
            .map(|entry| {
                let (name, wanted) = entry.split_once('=').unwrap();
                format!(
                    "configurations.create('{name}') {{
                        canBeResolved = true
                        canBeConsumed = false
                        attributes.attribute(variant, '{wanted}')
                    }}
                    dependencies.add('{name}', project(':producer'))\n"
                )
            })
            .collect();
        std::fs::write(
            root.join("consumer/build.gradle"),
            format!("{prelude}{consumer_variants}{consumer_targets}"),
        )
        .unwrap();
        let mut options = SyncOptions::new(root.clone());
        options.offline = true;
        let model = sync_gradle(&root, &options).unwrap();
        let consumer = model.modules.iter().find(|m| m.id == ":consumer").unwrap();
        consumer
            .compilations
            .iter()
            .map(|c| (c.name.clone(), c.classpath.clone()))
            .collect()
    }

    fn edge(compilation: &str) -> Vec<ClasspathItem> {
        vec![ClasspathItem::Compilation {
            module: ":producer".into(),
            compilation: compilation.into(),
        }]
    }

    fn classpath_of<'a>(
        all: &'a [(String, Vec<ClasspathItem>)],
        name: &str,
    ) -> &'a Vec<ClasspathItem> {
        &all.iter().find(|(n, _)| n == name).unwrap().1
    }

    /// Each consumer source set compiles against the producer variant Gradle
    /// selects for it: `commonMain` the metadata jar, owned by the root shared
    /// source set rather than by the last one (`webMain`); `jvmMain` the JVM
    /// jar; `androidMain` the Android variant, never the metadata jar.
    ///
    /// Runs the real init script, so it needs `gradle` on `PATH`.
    #[test]
    fn kmp_consumer_edges_follow_the_variant_each_source_set_selects() {
        if lacks("gradle on PATH", which::which("gradle").is_ok()) {
            return;
        }
        let producer = r#"
            def common = source('commonMain', [])
            def web = source('webMain', [common])
            def jvm = source('jvmMain', [common])
            def debug = source('androidDebug', [common])
            def target = { platform, jar, comps ->
                new Expando(platformType:platform, artifactsTaskName:jar, compilations:comps)
            }
            def comp = { set, name, classpath ->
                new Expando(name:name, defaultSourceSet:set,
                    compileDependencyConfigurationName:classpath,
                    output:new Expando(classesDirs:files()))
            }
            extensions.add('kotlin', new Expando(
                targets:[
                    target('common', 'metadataJar',
                        [comp(common, 'main', 'metadata'), comp(web, 'main', 'metadata')]),
                    target('jvm', 'jvmJar', [comp(jvm, 'main', 'jvmCompileClasspath')]),
                    target('androidJvm', 'androidJar',
                        [comp(debug, 'debug', 'debugCompileClasspath')])],
                sourceSets:[common, web, jvm, debug]))
        "#;
        let consumer = r#"
            def common = source('commonMain', [])
            def jvm = source('jvmMain', [common])
            def android = source('androidMain', [common])
            def debug = source('androidDebug', [android])
            def comp = { set, name, classpath, sets ->
                new Expando(name:name, defaultSourceSet:set,
                    compileDependencyConfigurationName:classpath, allKotlinSourceSets:sets)
            }
            extensions.add('kotlin', new Expando(
                targets:[
                    new Expando(platformType:'common',
                        compilations:[comp(common, 'main', 'metadata', [common])]),
                    new Expando(platformType:'jvm',
                        compilations:[comp(jvm, 'main', 'jvmCompileClasspath', [jvm, common])]),
                    new Expando(platformType:'androidJvm', compilations:[
                        comp(debug, 'debug', 'debugCompileClasspath', [debug, android, common])])],
                sourceSets:[common, jvm, android, debug]))
        "#;
        let all = kmp_consumer_classpaths(
            producer,
            consumer,
            &[
                "commonMainResolvableDependenciesMetadata=metadata",
                "jvmMainResolvableDependenciesMetadata=metadata",
                "jvmCompileClasspath=jvm",
                "androidMainResolvableDependenciesMetadata=metadata",
                "debugCompileClasspath=android",
            ],
        );
        assert_eq!(classpath_of(&all, "commonMain"), &edge("commonMain"));
        assert_eq!(classpath_of(&all, "jvmMain"), &edge("jvmMain"));
        assert_eq!(classpath_of(&all, "androidMain"), &edge("androidDebug"));
        assert_eq!(classpath_of(&all, "androidDebug"), &edge("androidDebug"));
    }

    /// With no `commonMain`, the metadata jar still has one deterministic
    /// owner: the first source set, by name, that has no parent among the
    /// target's own.
    ///
    /// Runs the real init script, so it needs `gradle` on `PATH`.
    #[test]
    fn kmp_metadata_jar_has_one_owner_without_a_common_main() {
        if lacks("gradle on PATH", which::which("gradle").is_ok()) {
            return;
        }
        let producer = r#"
            def first = source('sharedMain', [])
            def second = source('nativeMain', [])
            def comps = [first, second].collect { new Expando(name:'main', defaultSourceSet:it,
                output:new Expando(classesDirs:files())) }
            extensions.add('kotlin', new Expando(
                targets:[new Expando(platformType:'common', artifactsTaskName:'metadataJar',
                    compilations:comps)],
                sourceSets:[first, second]))
        "#;
        let consumer = r#"
            def common = source('commonMain', [])
            def comp = new Expando(name:'main', defaultSourceSet:common,
                compileDependencyConfigurationName:'metadata', allKotlinSourceSets:[common])
            extensions.add('kotlin', new Expando(
                targets:[new Expando(platformType:'common', compilations:[comp])],
                sourceSets:[common]))
        "#;
        let all = kmp_consumer_classpaths(
            producer,
            consumer,
            &["commonMainResolvableDependenciesMetadata=metadata"],
        );
        assert_eq!(classpath_of(&all, "commonMain"), &edge("nativeMain"));
    }

    #[test]
    fn kotlin_extension_reports_source_sets_and_generated_roots_without_java() {
        if lacks("gradle on PATH", which::which("gradle").is_ok()) {
            return;
        }
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        for path in [
            "src/commonMain/kotlin",
            "src/jvmMain/kotlin",
            "build/generated/ksp/metadata/commonMain/kotlin",
            "build/custom/kotlin",
        ] {
            std::fs::create_dir_all(root.join(path)).unwrap();
        }
        std::fs::write(root.join("settings.gradle"), "rootProject.name = 'sets'").unwrap();
        std::fs::write(root.join("build.gradle"),r#"
            def source = { n, parents ->
                new Expando(name:n, dependsOn:parents, kotlin:new Expando(srcDirs:[file("src/$n/kotlin")]))
            }
            def common = source('commonMain',[])
            def jvm = source('jvmMain',[common])
            def wasm = source('wasmJsMain',[common])
            def android = source('androidMain',[common])
            def debug = source('androidDebug',[android])
            tasks.register('kspKotlinJvm') {
                ext.kotlinOutputDir = file('build/custom/kotlin')
            }
            class CompilerPluginConfig {
                Map allOptions() { [compose:[new Expando(key:'key', value:'value')]] }
            }
            def plugins = objects.listProperty(CompilerPluginConfig)
            plugins.add(new CompilerPluginConfig())
            def options = new Expando(freeCompilerArgs:['-Xcontext-parameters'], jvmDefault:'ENABLE')
            def taskModel = new Expando(compilerOptions:options, pluginOptions:plugins)
            def compilation = new Expando(defaultSourceSet:jvm,compileTaskProvider:taskModel)
            def platform = new Expando(platformType:'jvm', compilations:[compilation])
            class BrokenTarget {
                def getCompilations() { throw new NoSuchMethodError("incompatible KGP") }
            }
            class BrokenSet {
                def getName() { throw new LinkageError("incompatible source set") }
            }
            def androidTarget = new Expando(platformType:'androidJvm',
                compilations:[new Expando(defaultSourceSet:debug, allKotlinSourceSets:[common,android,debug])])
            def wasmTarget = new Expando(platformType:'wasm',
                compilations:[new Expando(defaultSourceSet:wasm)])
            extensions.add('kotlin',new Expando(kotlinPluginVersion:'1.9.25', targets:[new BrokenTarget(),platform,androidTarget,wasmTarget],
                sourceSets:[new BrokenSet(),common,jvm,android,debug,wasm]))
        "#).unwrap();
        let mut options = SyncOptions::new(root.clone());
        options.offline = true;
        let model = sync_gradle(&root, &options).unwrap();
        let module = &model.modules[0];
        let jvm = module
            .compilations
            .iter()
            .find(|c| c.name == "jvmMain")
            .unwrap();
        assert_eq!(jvm.kmp_depends_on, ["commonMain"]);
        let set = |name: &str| module.compilations.iter().find(|c| c.name == name).unwrap();
        assert_eq!(
            module.compiler.as_ref().unwrap().kotlin_version.as_deref(),
            Some("1.9.25")
        );
        assert!(set("commonMain").kotlin_compiler_args.is_none());
        assert_eq!(
            set("commonMain").kmp_metadata_visibility,
            Some(vlie_common::KmpMetadataVisibility::ResolvedPlatforms)
        );
        assert_eq!(
            set("androidMain").target_platform,
            vlie_common::TargetPlatform::Android
        );
        assert_eq!(
            set("wasmJsMain").target_platform,
            vlie_common::TargetPlatform::Wasm
        );
        assert!(
            set("commonMain")
                .source_roots
                .iter()
                .any(|r| r == "build/generated/ksp/metadata/commonMain/kotlin")
        );
        assert!(jvm.source_roots.iter().any(|r| r == "build/custom/kotlin"));
        assert_eq!(
            jvm.kotlin_compiler_args.as_ref().unwrap().as_slice(),
            [
                "-jvm-default",
                "enable",
                "-Xcontext-parameters",
                "-P",
                "plugin:compose:key=value"
            ]
        );
        assert!(
            module
                .source_roots
                .iter()
                .any(|r| r.generated && r.language.as_deref() == Some("kotlin"))
        );
    }

    /// Source-set `languageSettings` (opt-in markers, language/API versions,
    /// progressive mode, and enabled language features) are captured for
    /// common compilations both with and without a metadata compile task,
    /// combined with concrete task compiler arguments without duplicating
    /// opt-ins, applied to single-target Kotlin source sets as well, and
    /// never leaked to unrelated compilations.
    #[test]
    fn kotlin_source_set_language_settings_reach_common_and_scoped_compilations() {
        if lacks("gradle on PATH", which::which("gradle").is_ok()) {
            return;
        }
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        for path in [
            "no-task/src/commonMain/kotlin",
            "no-task/src/commonTest/kotlin",
            "no-task/src/jvmMain/kotlin",
            "no-task/src/jsMain/kotlin",
            "no-task/src/nativeMain/kotlin",
            "with-metadata-task/src/commonMain/kotlin",
            "single-target/src/main/kotlin",
            "single-target/src/test/kotlin",
        ] {
            std::fs::create_dir_all(root.join(path)).unwrap();
        }
        std::fs::write(
            root.join("settings.gradle"),
            "rootProject.name = 'kmp-lang-settings'\n\
             include ':no-task', ':with-metadata-task', ':single-target'\n",
        )
        .unwrap();
        std::fs::write(
            root.join("no-task/build.gradle"),
            r#"
            def source = { n, parents, settings ->
                new Expando(
                    name: n,
                    dependsOn: parents,
                    languageSettings: settings,
                    kotlin: new Expando(srcDirs: [file("src/$n/kotlin")])
                )
            }
            def commonMain = source('commonMain', [], new Expando(
                languageVersion: '2.1',
                apiVersion: '2.0',
                progressiveMode: true,
                enabledLanguageFeatures: ['ContextReceivers'] as LinkedHashSet,
                optInAnnotationsInUse: [
                    'com.example.api.InternalApi',
                    'kotlin.RequiresOptIn',
                ] as LinkedHashSet,
            ))
            def commonTest = source('commonTest', [], new Expando(
                optInAnnotationsInUse: ['com.example.TestOnlyOptIn'] as LinkedHashSet,
            ))
            def jvmMain = source('jvmMain', [commonMain], new Expando(
                optInAnnotationsInUse: [
                    'com.example.api.InternalApi',
                    'com.example.JvmOnlyOptIn',
                ] as LinkedHashSet,
            ))
            def jsMain = source('jsMain', [commonMain], new Expando(
                optInAnnotationsInUse: [] as LinkedHashSet,
            ))
            def nativeMain = source('nativeMain', [commonMain], null)

            def jvmTask = new Expando(compilerOptions: new Expando(
                optIn: ['com.example.api.InternalApi'],
                freeCompilerArgs: ['-Xjsr305=strict'],
            ))
            def jsTask = new Expando(compilerOptions: new Expando(
                freeCompilerArgs: ['-Xir-per-module'],
            ))

            def jvmTarget = new Expando(platformType: 'jvm', compilations: [
                new Expando(defaultSourceSet: jvmMain, compileTaskProvider: jvmTask),
            ])
            def jsTarget = new Expando(platformType: 'js', compilations: [
                new Expando(defaultSourceSet: jsMain, compileTaskProvider: jsTask),
            ])
            def commonTarget = new Expando(platformType: 'common', compilations: [
                new Expando(defaultSourceSet: commonMain),
            ])
            extensions.add('kotlin', new Expando(
                kotlinPluginVersion: '2.1.20',
                targets: [commonTarget, jvmTarget, jsTarget],
                sourceSets: [commonMain, commonTest, jvmMain, jsMain, nativeMain],
            ))
            "#,
        )
        .unwrap();
        std::fs::write(
            root.join("with-metadata-task/build.gradle"),
            r#"
            def commonMain = new Expando(
                name: 'commonMain',
                dependsOn: [],
                languageSettings: new Expando(
                    optInAnnotationsInUse: ['com.example.api.InternalApi'] as LinkedHashSet,
                ),
                kotlin: new Expando(srcDirs: [file('src/commonMain/kotlin')]),
            )
            def metadataTask = new Expando(compilerOptions: new Expando(
                optIn: [],
                freeCompilerArgs: ['-Xexpect-actual-classes'],
            ))
            def commonTarget = new Expando(platformType: 'common', compilations: [
                new Expando(defaultSourceSet: commonMain, compileTaskProvider: metadataTask),
            ])
            extensions.add('kotlin', new Expando(
                kotlinPluginVersion: '2.1.20',
                targets: [commonTarget],
                sourceSets: [commonMain],
            ))
            "#,
        )
        .unwrap();
        std::fs::write(
            root.join("single-target/build.gradle"),
            r#"
            def mainSet = new Expando(
                name: 'main',
                dependsOn: [],
                languageSettings: new Expando(
                    optInAnnotationsInUse: ['com.example.SingleTargetOptIn'] as LinkedHashSet,
                ),
                kotlin: new Expando(srcDirs: [file('src/main/kotlin')]),
            )
            def testSet = new Expando(
                name: 'test',
                dependsOn: [],
                languageSettings: new Expando(
                    optInAnnotationsInUse: [] as LinkedHashSet,
                ),
                kotlin: new Expando(srcDirs: [file('src/test/kotlin')]),
            )
            extensions.add('kotlin', new Expando(
                kotlinPluginVersion: '2.1.20',
                sourceSets: [mainSet, testSet],
            ))
            "#,
        )
        .unwrap();

        let mut options = SyncOptions::new(root.clone());
        options.offline = true;
        let model = sync_gradle(&root, &options).unwrap();
        let comp = |module_id: &str, name: &str| {
            model
                .modules
                .iter()
                .find(|m| m.id == module_id)
                .unwrap_or_else(|| panic!("missing module {module_id}"))
                .compilations
                .iter()
                .find(|c| c.name == name)
                .unwrap_or_else(|| panic!("missing compilation {module_id}:{name}"))
        };

        let common_args = comp(":no-task", "commonMain")
            .kotlin_compiler_args
            .as_deref()
            .expect("commonMain should record languageSettings as kotlin_compiler_args");
        assert!(
            common_args.contains(&"-opt-in=com.example.api.InternalApi".to_owned()),
            "commonMain missing InternalApi opt-in: {common_args:?}"
        );
        assert!(
            common_args.contains(&"-opt-in=kotlin.RequiresOptIn".to_owned()),
            "commonMain missing RequiresOptIn opt-in: {common_args:?}"
        );
        assert!(
            common_args
                .windows(2)
                .any(|w| w == ["-language-version", "2.1"]),
            "commonMain missing -language-version 2.1: {common_args:?}"
        );
        assert!(
            common_args.windows(2).any(|w| w == ["-api-version", "2.0"]),
            "commonMain missing -api-version 2.0: {common_args:?}"
        );
        assert!(
            common_args.contains(&"-progressive".to_owned()),
            "commonMain missing -progressive: {common_args:?}"
        );
        assert!(
            common_args.contains(&"-XXLanguage:+ContextReceivers".to_owned()),
            "commonMain missing enabled language feature: {common_args:?}"
        );
        assert!(
            !common_args.contains(&"-opt-in=com.example.TestOnlyOptIn".to_owned()),
            "commonMain must not inherit commonTest opt-in: {common_args:?}"
        );
        assert!(
            !common_args.contains(&"-opt-in=com.example.JvmOnlyOptIn".to_owned()),
            "commonMain must not inherit jvmMain opt-in: {common_args:?}"
        );

        let common_test_args = comp(":no-task", "commonTest")
            .kotlin_compiler_args
            .as_deref()
            .expect("commonTest should record its own languageSettings");
        assert!(
            common_test_args.contains(&"-opt-in=com.example.TestOnlyOptIn".to_owned()),
            "commonTest missing TestOnlyOptIn: {common_test_args:?}"
        );
        assert!(
            !common_test_args.contains(&"-opt-in=com.example.api.InternalApi".to_owned()),
            "commonTest must not inherit commonMain opt-in: {common_test_args:?}"
        );
        assert!(
            !common_test_args.contains(&"-opt-in=com.example.JvmOnlyOptIn".to_owned()),
            "commonTest must not inherit jvmMain opt-in: {common_test_args:?}"
        );
        assert!(
            !common_test_args.contains(&"-progressive".to_owned()),
            "commonTest must not inherit commonMain progressiveMode: {common_test_args:?}"
        );

        let jvm_args = comp(":no-task", "jvmMain")
            .kotlin_compiler_args
            .as_deref()
            .expect("jvmMain should record task and source-set args");
        assert!(
            jvm_args.contains(&"-Xjsr305=strict".to_owned()),
            "jvmMain missing task freeCompilerArgs: {jvm_args:?}"
        );
        assert_eq!(
            jvm_args
                .iter()
                .filter(|arg| arg.as_str() == "-opt-in=com.example.api.InternalApi")
                .count(),
            1,
            "jvmMain should record InternalApi opt-in once: {jvm_args:?}"
        );
        assert!(
            jvm_args.contains(&"-opt-in=com.example.JvmOnlyOptIn".to_owned()),
            "jvmMain missing JvmOnlyOptIn: {jvm_args:?}"
        );
        assert!(
            !jvm_args.contains(&"-opt-in=com.example.TestOnlyOptIn".to_owned()),
            "jvmMain must not inherit commonTest opt-in: {jvm_args:?}"
        );

        let js_args = comp(":no-task", "jsMain")
            .kotlin_compiler_args
            .as_deref()
            .expect("jsMain should record its task args");
        assert!(
            js_args.contains(&"-Xir-per-module".to_owned()),
            "jsMain missing task freeCompilerArgs: {js_args:?}"
        );
        assert!(
            !js_args.iter().any(|arg| arg.starts_with("-opt-in=")),
            "jsMain must not inherit opt-ins from other source sets: {js_args:?}"
        );

        assert!(
            comp(":no-task", "nativeMain")
                .kotlin_compiler_args
                .is_none(),
            "nativeMain with no task and no languageSettings should keep kotlin_compiler_args unset"
        );

        let metadata_args = comp(":with-metadata-task", "commonMain")
            .kotlin_compiler_args
            .as_deref()
            .expect("commonMain with metadata task should record both task and languageSettings args");
        assert!(
            metadata_args.contains(&"-Xexpect-actual-classes".to_owned()),
            "metadata commonMain missing task freeCompilerArgs: {metadata_args:?}"
        );
        assert!(
            metadata_args.contains(&"-opt-in=com.example.api.InternalApi".to_owned()),
            "metadata commonMain missing languageSettings opt-in: {metadata_args:?}"
        );

        let single_main_args = comp(":single-target", "main")
            .kotlin_compiler_args
            .as_deref()
            .expect("single-target main should record languageSettings");
        assert!(
            single_main_args.contains(&"-opt-in=com.example.SingleTargetOptIn".to_owned()),
            "single-target main missing SingleTargetOptIn: {single_main_args:?}"
        );
        assert!(
            comp(":single-target", "test")
                .kotlin_compiler_args
                .is_none(),
            "single-target test with no task and empty languageSettings should stay unset"
        );
    }

    /// A platform compilation records the variant its compile classpath
    /// resolved each Kotlin library to, as Gradle's module metadata names
    /// it, and leaves out a library whose variant has no Kotlin platform.
    /// It is marked as its compilation's default source set, which the
    /// shared `commonMain` is not.
    #[test]
    fn a_platform_compilation_records_the_kotlin_variant_of_each_library() {
        if lacks("gradle on PATH", which::which("gradle").is_ok()) {
            return;
        }
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        for path in ["src/commonMain/kotlin", "src/jvmMain/kotlin"] {
            std::fs::create_dir_all(root.join(path)).unwrap();
        }
        // A Maven repository holding a multiplatform library, whose root
        // module's jvm variant is available at its jvm module, and a plain
        // library, as Gradle publishes them.
        let publish = |group: &str, name: &str, variants: Option<serde_json::Value>| {
            let dir = root.join("repo").join(group).join(name).join("1.0");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                dir.join(format!("{name}-1.0.pom")),
                format!(
                    "<project><modelVersion>4.0.0</modelVersion><groupId>{group}</groupId>\
                     <artifactId>{name}</artifactId><version>1.0</version></project>"
                ),
            )
            .unwrap();
            std::fs::write(dir.join(format!("{name}-1.0.jar")), b"").unwrap();
            // Gradle reads module metadata whose first key is `formatVersion`.
            if let Some(variants) = variants {
                let module = format!(
                    r#"{{"formatVersion":"1.1","component":{{"group":"{group}","module":"{name}","version":"1.0"}},"variants":{variants}}}"#
                );
                std::fs::write(dir.join(format!("{name}-1.0.module")), module).unwrap();
            }
        };
        let attributes = serde_json::json!({
            "org.gradle.usage": "java-api",
            "org.jetbrains.kotlin.platform.type": "jvm"
        });
        publish(
            "fixture",
            "kmplib",
            Some(serde_json::json!([{
                "name": "jvmApiElements-published",
                "attributes": attributes,
                "available-at": {"url": "../../kmplib-jvm/1.0/kmplib-jvm-1.0.module",
                    "group": "fixture", "module": "kmplib-jvm", "version": "1.0"}
            }])),
        );
        publish(
            "fixture",
            "kmplib-jvm",
            Some(serde_json::json!([{
                "name": "jvmApiElements-published",
                "attributes": attributes,
                "files": [{"name": "kmplib-jvm-1.0.jar", "url": "kmplib-jvm-1.0.jar"}]
            }])),
        );
        publish("plain", "lib", None);
        std::fs::write(
            root.join("settings.gradle"),
            "rootProject.name = 'variants'",
        )
        .unwrap();
        std::fs::write(root.join("build.gradle"), r#"
            repositories {
                maven {
                    url = uri('repo')
                    metadataSources { gradleMetadata(); mavenPom() }
                }
            }
            def platformType = Attribute.of('org.jetbrains.kotlin.platform.type', String)
            configurations {
                jvmCompileClasspath {
                    canBeResolved = true
                    canBeConsumed = false
                    attributes {
                        attribute(platformType, 'jvm')
                        attribute(Usage.USAGE_ATTRIBUTE, objects.named(Usage, 'java-api'))
                    }
                }
            }
            dependencies {
                jvmCompileClasspath 'fixture:kmplib:1.0'
                jvmCompileClasspath 'plain:lib:1.0'
            }
            def source = { n, parents ->
                new Expando(name:n, dependsOn:parents, kotlin:new Expando(srcDirs:[file("src/$n/kotlin")]))
            }
            def common = source('commonMain',[])
            def jvm = source('jvmMain',[common])
            def compilation = new Expando(defaultSourceSet:jvm, compileDependencyConfigurationName:'jvmCompileClasspath')
            def platform = new Expando(platformType:'jvm', compilations:[compilation])
            extensions.add('kotlin',new Expando(kotlinPluginVersion:'2.4.20', targets:[platform],
                sourceSets:[common,jvm]))
        "#).unwrap();
        let mut options = SyncOptions::new(root.clone());
        options.offline = true;
        let model = sync_gradle(&root, &options).unwrap();
        let set = |name: &str| {
            model.modules[0]
                .compilations
                .iter()
                .find(|c| c.name == name)
                .unwrap()
                .clone()
        };
        let variant = vec!["jvmApiElements-published".to_owned()];
        assert_eq!(
            set("jvmMain").kmp_variants,
            Some(std::collections::BTreeMap::from([
                ("fixture:kmplib".to_owned(), variant.clone()),
                ("fixture:kmplib-jvm".to_owned(), variant),
            ]))
        );
        assert_eq!(set("commonMain").kmp_variants, None);
        assert_eq!(
            set("commonMain").kmp_metadata_visibility,
            Some(vlie_common::KmpMetadataVisibility::AllPlatforms)
        );
        assert_eq!(set("jvmMain").kmp_metadata_visibility, None);
        assert!(set("jvmMain").kmp_default_source_set);
        assert!(!set("commonMain").kmp_default_source_set);
    }

    #[test]
    fn android_main_uses_the_debug_kotlin_task_and_its_generated_outputs() {
        if lacks("gradle on PATH", which::which("gradle").is_ok()) {
            return;
        }
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        for path in [
            "src/main/kotlin",
            "build/generated/ksp/debug/kotlin",
            "build/generated/source/kapt/debug",
            "build/generated/data_binding_base_class_source_out/debug/out",
            "build/intermediates/compile_r_class_jar/debug",
        ] {
            std::fs::create_dir_all(root.join(path)).unwrap();
        }
        let resources = root.join("build/intermediates/compile_r_class_jar/debug/R.jar");
        std::fs::write(&resources, []).unwrap();
        std::fs::write(root.join("settings.gradle"), "rootProject.name = 'mobile'").unwrap();
        std::fs::write(
            root.join("build.gradle"),
            r#"
            extensions.add('android',new Expando(sourceSets:[],bootClasspath:[]))
            def main = new Expando(name:'main', kotlin:new Expando(srcDirs:[file('src/main/kotlin')]))
            def release = new Expando(name:'release', kotlin:new Expando(srcDirs:[]))
            extensions.add('kotlin',new Expando(sourceSets:[main,release]))
            tasks.register('kspReleaseKotlin') { doLast { throw new GradleException('wrong variant') } }
            tasks.register('compileDebugKotlin') {
                ext.kotlinOptions = new Expando(languageVersion:'1.9',jvmTarget:'17',
                    freeCompilerArgs:['-Xjsr305=strict'])
            }
            "#,
        )
        .unwrap();
        let mut options = SyncOptions::new(root.clone());
        options.offline = true;
        let model = sync_gradle(&root, &options).unwrap();
        let module = &model.modules[0];
        let main = module
            .compilations
            .iter()
            .find(|c| c.name == "main")
            .unwrap();
        assert_eq!(main.target_platform, vlie_common::TargetPlatform::Android);
        assert!(module.compilations.iter().all(|c| c.name != "release"));
        assert_eq!(
            main.kotlin_compiler_args.as_ref().unwrap(),
            &[
                "-language-version",
                "1.9",
                "-jvm-target",
                "17",
                "-Xjsr305=strict"
            ]
        );
        for (dir, language) in [
            ("ksp/debug/kotlin", "kotlin"),
            ("source/kapt/debug", "java"),
            ("data_binding_base_class_source_out/debug/out", "java"),
        ] {
            let path = format!("build/generated/{dir}");
            assert!(main.source_roots.contains(&path), "{path}");
            assert!(
                module.source_roots.iter().any(|r| r.path == path
                    && r.generated
                    && r.language.as_deref() == Some(language))
            );
        }
        assert!(
            model
                .jar_pool
                .iter()
                .any(|a| Path::new(&a.path) == resources)
        );
    }

    /// Two syncs get two init scripts, and each is gone once dropped.
    #[test]
    fn each_sync_writes_its_own_init_script() {
        let a = bundled_gradle_init_script().unwrap();
        let b = bundled_gradle_init_script().unwrap();
        assert_ne!(a.path(), b.path());
        assert!(a.path().is_file() && b.path().is_file());
        let dir = a.path().parent().unwrap().to_path_buf();
        drop(a);
        assert!(!dir.exists());
        assert!(b.path().is_file());
    }

    /// REQ-9761: an archive another project builds for a compile classpath,
    /// as elasticsearch's shadow jar of the opensaml security API, is built
    /// during the sync, so javac and Vlie read it. Needs `gradle` on `PATH`,
    /// as the tests above do.
    #[test]
    fn an_archive_another_project_builds_for_a_classpath_is_built() {
        if lacks("gradle on PATH", which::which("gradle").is_ok()) {
            return;
        }
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let write = |p: &str, text: &str| {
            let path = root.join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write(
            "settings.gradle",
            "rootProject.name = 'p'\ninclude 'lib', 'app'\n",
        );
        write(
            "lib/build.gradle",
            "plugins { id 'java' }\n\
             tasks.register('fatJar', Jar) { archiveFileName = 'fat.jar'; from sourceSets.main.output }\n",
        );
        write(
            "lib/src/main/java/l/L.java",
            "package l; public class L {}\n",
        );
        write(
            "app/build.gradle",
            "plugins { id 'java' }\n\
             evaluationDependsOn(':lib')\n\
             def fat = rootProject.project(':lib').tasks.named('fatJar')\n\
             dependencies { implementation files(fat) }\n",
        );
        write(
            "app/src/main/java/a/A.java",
            "package a; class A { l.L l; }\n",
        );

        let mut options = SyncOptions::new(root.clone());
        options.offline = true;
        sync_gradle(&root, &options).unwrap();
        assert!(root.join("lib/build/libs/fat.jar").is_file());
    }

    /// REQ-9761: a task of the project that writes a file the compile task
    /// reads, and compiles nothing, runs during the sync, as elasticsearch
    /// extracts the stub its argument provider patches into `java.base`.
    /// Needs `gradle` on `PATH`, as the tests above do.
    #[test]
    fn a_compile_tasks_input_task_runs() {
        if lacks("gradle on PATH", which::which("gradle").is_ok()) {
            return;
        }
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let write = |p: &str, text: &str| {
            let path = root.join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        // Both generation and model extraction must use the fixture's own
        // Gradle home, even when the parent process exports GRADLE_USER_HOME.
        write(
            "settings.gradle",
            "rootProject.name = 'p'\n\
             assert gradle.gradleUserHomeDir.canonicalFile.parentFile == settingsDir.canonicalFile\n",
        );
        write(
            "build.gradle",
            "plugins { id 'java' }\n\
             def stub = tasks.register('extractStub') {\n\
               def out = layout.buildDirectory.file('stub.jar')\n\
               outputs.file(out)\n\
               doLast { out.get().asFile.text = '' }\n\
             }\n\
             tasks.named('compileJava') { dependsOn stub }\n",
        );
        write("src/main/java/p/A.java", "package p; class A {}\n");

        let mut options = SyncOptions::new(root.clone());
        options.offline = true;
        sync_gradle(&root, &options).unwrap();
        assert!(root.join("build/stub.jar").is_file());
    }

    /// ADR-0616: a compile task's processor path reaches its compilation's
    /// arguments as the `-processorpath` Gradle passes javac. Needs `gradle`
    /// on `PATH`, as the tests above do.
    #[test]
    fn a_compile_tasks_processor_path_reaches_its_arguments() {
        if lacks("gradle on PATH", which::which("gradle").is_ok()) {
            return;
        }
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let write = |p: &str, text: &str| {
            let path = root.join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write("settings.gradle", "rootProject.name = 'p'\n");
        write(
            "build.gradle",
            "plugins { id 'java' }\ndependencies { testAnnotationProcessor files('libs/proc.jar') }\n",
        );
        write("libs/proc.jar", "");
        write("src/main/java/p/A.java", "package p; class A {}\n");
        write("src/test/java/p/ATest.java", "package p; class ATest {}\n");

        let mut options = SyncOptions::new(root.clone());
        options.offline = true;
        let config = sync_gradle(&root, &options).unwrap();
        let args = |name: &str| {
            config.modules[0]
                .compilations
                .iter()
                .find(|c| c.name == name)
                .and_then(|c| c.java_compiler_args.clone())
                .unwrap_or_default()
        };
        let processor_path = [
            "-processorpath".to_string(),
            root.join("libs/proc.jar").display().to_string(),
        ];
        assert!(
            args("test").windows(2).any(|w| w == processor_path),
            "{:?}",
            args("test")
        );
        assert!(!args("main").iter().any(|a| a == "-processorpath"));
    }

    /// REQ-9761: the directory an `-s` among a compile task's own arguments
    /// names is where its processors write, as elasticsearch's esql compute
    /// writes to `src/main/generated` through an argument provider, so it is
    /// a root of the compilation. Needs `gradle` on `PATH`, as the tests
    /// above do.
    #[test]
    fn a_compile_tasks_own_source_output_is_its_root() {
        if lacks("gradle on PATH", which::which("gradle").is_ok()) {
            return;
        }
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let write = |p: &str, text: &str| {
            let path = root.join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write("settings.gradle", "rootProject.name = 'p'\n");
        write(
            "build.gradle",
            "plugins { id 'java' }\n\
             def gen = layout.projectDirectory.dir('src/main/generated')\n\
             tasks.named('compileJava') {\n\
               options.compilerArgumentProviders.add({ ['-s', gen.asFile.path] } as org.gradle.process.CommandLineArgumentProvider)\n\
             }\n",
        );
        write("src/main/java/p/A.java", "package p; class A {}\n");
        write("src/main/generated/p/G.java", "package p; class G {}\n");

        let mut options = SyncOptions::new(root.clone());
        options.offline = true;
        let config = sync_gradle(&root, &options).unwrap();
        let main = config.modules[0]
            .compilations
            .iter()
            .find(|c| c.name == "main")
            .unwrap();
        assert!(
            main.source_roots.iter().any(|r| r == "src/main/generated"),
            "{:?}",
            main.source_roots
        );
    }

    /// REQ-9903: a source set's filter and its compile task's excludes reach
    /// the source root. Needs `gradle` on `PATH`, as the test above does.
    #[test]
    fn a_source_sets_excludes_reach_its_root() {
        if lacks("gradle on PATH", which::which("gradle").is_ok()) {
            return;
        }
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let write = |p: &str, text: &str| {
            let path = root.join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write("settings.gradle", "rootProject.name = 'p'\n");
        write(
            "build.gradle",
            "plugins { id 'java' }\n\
             sourceSets.main.java.exclude '**/Gen*.java'\n\
             tasks.named('compileJava') { exclude 'module-info.java' }\n",
        );
        write("src/main/java/p/A.java", "package p; class A {}\n");

        let mut options = SyncOptions::new(root.clone());
        options.offline = true;
        let config = sync_gradle(&root, &options).unwrap();

        let main = config.modules[0]
            .source_roots
            .iter()
            .find(|r| r.path == "src/main/java")
            .unwrap();
        assert_eq!(main.excludes, ["**/Gen*.java", "module-info.java"]);
    }

    /// Writes a Gradle build whose `app` module compiles with a processor that
    /// reports an error on each root element, into a new temporary directory.
    fn processor_project() -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let write = |p: &str, text: &str| {
            let path = root.join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write(
            "settings.gradle",
            "rootProject.name = 'p'\ninclude 'proc', 'app'\n",
        );
        write("proc/build.gradle", "plugins { id 'java' }\n");
        write(
            "proc/src/main/java/proc/Complain.java",
            "package proc;\n\
             import java.util.Set;\n\
             import javax.annotation.processing.*;\n\
             import javax.lang.model.SourceVersion;\n\
             import javax.lang.model.element.*;\n\
             @SupportedAnnotationTypes(\"*\")\n\
             public class Complain extends AbstractProcessor {\n\
             \x20   public boolean process(Set<? extends TypeElement> types, RoundEnvironment env) {\n\
             \x20       for (Element e : env.getRootElements()) {\n\
             \x20           processingEnv.getMessager().printError(\"no \" + e.getSimpleName(), e);\n\
             \x20       }\n\
             \x20       return false;\n\
             \x20   }\n\
             \x20   public SourceVersion getSupportedSourceVersion() { return SourceVersion.latest(); }\n\
             }\n",
        );
        write(
            "proc/src/main/resources/META-INF/services/javax.annotation.processing.Processor",
            "proc.Complain\n",
        );
        write(
            "app/build.gradle",
            "plugins { id 'java' }\ndependencies { annotationProcessor project(':proc') }\n",
        );
        write(
            "app/src/main/java/app/Target.java",
            "package app;\n\nclass Target {}\n",
        );

        (tmp, root)
    }

    /// Syncs [`processor_project`] with `mode`, with the capture plugin the
    /// JDK at `java_home` builds when capturing.
    fn sync_processor_project(
        java_home: &Path,
        mode: crate::sync::CaptureMode,
    ) -> (tempfile::TempDir, PathBuf, ProjectConfig) {
        let (tmp, root) = processor_project();
        let mut options = SyncOptions::new(root.clone()).capture_mode(mode);
        options.offline = true;
        if mode == crate::sync::CaptureMode::Enabled {
            options.capture = crate::sync::capture::CaptureKit::prepare(java_home);
            assert!(options.capture.is_some(), "the capture plugin didn't build");
        }
        options = options.with_trust_policy(crate::TrustPolicy::ClientTrusted);
        let config = crate::sync::sync(&root, &options).unwrap();
        (tmp, root, config)
    }

    /// ADR-0592: the sync's compile runs with the capture plugin, and a
    /// processor's `Messager` error reaches `.vlie/captured.json` with its
    /// file, position and processor.
    #[test]
    fn a_processors_messager_error_is_captured_with_its_position() {
        if lacks("gradle on PATH", which::which("gradle").is_ok()) {
            return;
        }
        let Some(java_home) = std::env::var_os("JAVA_HOME").map(PathBuf::from) else {
            lacks("a JDK (JAVA_HOME)", false);
            return;
        };
        let (_tmp, root, config) =
            sync_processor_project(&java_home, crate::sync::CaptureMode::Enabled);

        let captured = crate::sync::capture::load_captured(&root).expect("no captured.json");
        let app = config
            .modules
            .iter()
            .find(|m| m.id.ends_with("app"))
            .unwrap();
        let compilation = captured
            .compilations
            .iter()
            .find(|c| c.module.as_deref() == Some(app.id.as_str()))
            .unwrap_or_else(|| panic!("no compilation of {}: {captured:?}", app.id));
        let error = compilation
            .diagnostics
            .iter()
            .find(|d| d.key == "compiler.err.proc.messager")
            .expect("no proc.messager");
        assert_eq!(error.message, "no Target");
        assert_eq!(error.processor.as_deref(), Some("proc.Complain"));
        assert!(
            error
                .file
                .as_deref()
                .unwrap()
                .ends_with("app/src/main/java/app/Target.java")
        );
        assert_eq!((error.line, error.column), (3, 1));
    }

    /// REQ-6951: a sync with capture off imports the model a capturing sync
    /// imports, from the same compile, and records that capture is off.
    #[test]
    fn a_gradle_sync_with_capture_off_imports_the_same_model() {
        if lacks("gradle on PATH", which::which("gradle").is_ok()) {
            return;
        }
        let Some(java_home) = std::env::var_os("JAVA_HOME").map(PathBuf::from) else {
            lacks("a JDK (JAVA_HOME)", false);
            return;
        };
        let (_on_tmp, on_root, on) =
            sync_processor_project(&java_home, crate::sync::CaptureMode::Enabled);
        let (_off_tmp, off_root, off) =
            sync_processor_project(&java_home, crate::sync::CaptureMode::Disabled);

        let model = |config: &ProjectConfig, root: &Path| {
            serde_json::to_string(&config.modules)
                .unwrap()
                .replace(&root.display().to_string(), "<root>")
        };
        assert_eq!(model(&on, &on_root), model(&off, &off_root));
        let captured = crate::sync::capture::load_captured(&off_root).unwrap();
        assert!(captured.disabled && captured.compilations.is_empty());
    }

    fn empty_project_config() -> ProjectConfig {
        ProjectConfig {
            build_files: None,
            module_edges_complete: None,
            included_builds: Vec::new(),
            failed_builds: Vec::new(),
            version: 1,
            synced_at: None,
            build_system: Some("gradle".to_string()),
            modules: Vec::new(),
            jar_pool: Vec::new(),
            working_set: Vec::new(),
        }
    }

    fn module(id: &str, path: &str) -> ModuleConfig {
        ModuleConfig {
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies: Vec::new(),
            id: id.to_string(),
            display_name: None,
            path: Some(path.to_string()),
            source_roots: Vec::new(),
            dependencies: Vec::new(),
            dependency_refs: Vec::new(),
            module_deps: Vec::new(),
            compiler: None,
            compilations: Vec::new(),
            java_module: None,
            declared_java_module: None,
            coordinates: None,
        }
    }

    fn jar(path: &str) -> DependencyConfig {
        DependencyConfig {
            id: path.to_string(),
            group: "g".to_string(),
            artifact: "a".to_string(),
            version: "1.0".to_string(),
            classifier: None,
            path: path.to_string(),
            source_path: None,
            scope: "compile".to_string(),
            direct: true,
        }
    }

    /// Regression: `buildSrc` is never a member of `rootProject.allprojects`,
    /// so its own model is synced separately (with `buildSrc` itself as the
    /// invocation root) and merged in here. The merge must remap every id
    /// and path so the result reads as if `buildSrc` were an ordinary
    /// subproject — a raw splice would collide `buildSrc`'s own root module
    /// id (`:`) with the outer build's root, and would leave its
    /// `dependency_refs` pointing at the *outer* jar_pool's indices instead
    /// of its own (now-shifted) ones.
    #[test]
    fn merge_buildsrc_model_remaps_ids_paths_and_jar_indices() {
        let mut raw = empty_project_config();
        raw.jar_pool.push(jar("/outer.jar"));
        raw.modules.push(module(":", "."));

        let mut buildsrc_raw = empty_project_config();
        buildsrc_raw.jar_pool.push(jar("/gradle-api.jar"));
        let mut root_module = module(":", "");
        root_module.dependency_refs.push(DependencyRef {
            index: 0,
            scope: "compile".to_string(),
        });
        root_module.module_deps.push(ModuleDepConfig {
            id: ":".to_string(),
            scope: "compile".to_string(),
            exported: false,
            compilation: None,
        });
        buildsrc_raw.modules.push(root_module);

        merge_buildsrc_model(Path::new("/w"), &mut raw, buildsrc_raw);

        assert_eq!(raw.jar_pool.len(), 2, "both jar pools must be present");
        assert_eq!(raw.modules.len(), 2, "the outer module plus buildSrc's");
        let merged = raw.modules.iter().find(|m| m.id == ":buildSrc").expect(
            "buildSrc's own root module (id \":\") must be remapped to \":buildSrc\", not \
             collide with the outer build's own root",
        );
        assert_eq!(merged.path.as_deref(), Some("buildSrc"));
        assert_eq!(
            merged.dependency_refs[0].index, 1,
            "buildSrc's own dependency_refs must be shifted by the outer jar_pool's length"
        );
        assert_eq!(
            merged.module_deps[0].id, ":buildSrc",
            "a buildSrc-internal module_dep must be remapped the same way as the module id \
             it targets, or it would point at the outer build's root instead"
        );
    }

    /// Regression: the `kotlin-dsl` plugin's generated `kotlin-dsl-accessors`
    /// source set — Gradle-authored DSL plumbing calling internal runtime
    /// helpers no classpath here resolves — reported thousands of unrelated
    /// false positives once `buildSrc` started being modeled at all. It must
    /// never reach the merged model as a source root, while `buildSrc`'s own
    /// hand-written source root is kept and still gets the `buildSrc/`
    /// prefix.
    #[test]
    fn merge_buildsrc_model_drops_kotlin_dsl_generated_source_roots_but_keeps_real_ones() {
        let mut raw = empty_project_config();
        raw.modules.push(module(":", "."));

        let mut buildsrc_raw = empty_project_config();
        let mut root_module = module(":", "");
        root_module.source_roots = vec![
            SourceRootConfig {
                path: "src/main/kotlin".to_string(),
                kind: "source".to_string(),
                language: Some("kotlin".to_string()),
                generated: false,
                package_prefix: None,
                excludes: vec![],
            },
            SourceRootConfig {
                path: "build/generated-sources/kotlin-dsl-accessors/kotlin".to_string(),
                kind: "source".to_string(),
                language: Some("kotlin".to_string()),
                generated: false,
                package_prefix: None,
                excludes: vec![],
            },
        ];
        buildsrc_raw.modules.push(root_module);

        merge_buildsrc_model(Path::new("/w"), &mut raw, buildsrc_raw);
        drop_kotlin_dsl_roots(&mut raw);

        let merged = raw.modules.iter().find(|m| m.id == ":buildSrc").unwrap();
        assert_eq!(
            merged.source_roots.len(),
            1,
            "the generated kotlin-dsl-accessors root must be dropped, got {:?}",
            merged.source_roots
        );
        assert_eq!(merged.source_roots[0].path, "buildSrc/src/main/kotlin");
    }

    /// `find_gradle` must return an absolute path — see the matching
    /// `find_maven` test's doc comment for why a relative wrapper path is
    /// unsafe once `current_dir(root)` is applied to the spawned command.
    #[test]
    fn find_gradle_returns_absolute_path_for_wrapper() {
        let tmp = tempfile::TempDir::new().unwrap();
        let wrapper = tmp.path().join("gradlew");
        vlie_test_support::write_executable(&wrapper, "#!/bin/sh\n").unwrap();

        let found = find_gradle(tmp.path(), &SyncOptions::new(tmp.path().to_path_buf())).unwrap();
        assert!(found.is_absolute());
    }

    /// A build nested in the project without a wrapper of its own runs on
    /// the project's wrapper, as the outer build runs it; a wrapper above the
    /// project is never taken.
    #[test]
    fn a_nested_build_runs_on_the_projects_wrapper() {
        let tmp = tempfile::TempDir::new().unwrap();
        let outside = crate::sync::build_inputs::resolved(tmp.path());
        let project = outside.join("project");
        let nested = project.join("build-tools-internal");
        std::fs::create_dir_all(&nested).unwrap();
        let wrapper = |dir: &Path| {
            let path = dir.join("gradlew");
            vlie_test_support::write_executable(&path, "#!/bin/sh\n").unwrap();
            path
        };
        let options =
            SyncOptions::new(project.clone()).with_trust_policy(crate::TrustPolicy::ClientTrusted);
        wrapper(&outside);
        assert_ne!(
            find_gradle(&nested, &options).ok(),
            Some(outside.join("gradlew")),
            "a wrapper outside the project isn't the project's"
        );
        let own = wrapper(&project);
        assert_eq!(find_gradle(&nested, &options).unwrap(), own);
        let config = tempfile::TempDir::new().unwrap();
        crate::trust::trust_workspace_in(&nested, Some(config.path())).unwrap();
        let nested_only =
            SyncOptions::new(project).with_trust_config_dir(config.path().to_path_buf());
        assert_ne!(find_gradle(&nested, &nested_only).ok(), Some(own));
        let nested_own = wrapper(&nested);
        assert_eq!(find_gradle(&nested, &options).unwrap(), nested_own);
    }

    /// A build at a new temporary root whose wrapper names Gradle `release`
    /// and stands in for it: it appends its `JAVA_HOME` and arguments to
    /// `args.log`, fails as Gradle 6 fails on Java 25 when `JAVA_HOME` is a
    /// Java 25 home, and otherwise writes an empty model.
    fn fake_gradle_build(release: &str) -> tempfile::TempDir {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path();
        let properties = root.join("gradle/wrapper/gradle-wrapper.properties");
        std::fs::create_dir_all(properties.parent().unwrap()).unwrap();
        std::fs::write(
            &properties,
            format!(
                "distributionUrl=https\\://services.gradle.org/distributions/gradle-{release}-bin.zip\n"
            ),
        )
        .unwrap();
        let model = serde_json::to_string(&empty_project_config()).unwrap();
        let wrapper = root.join("gradlew");
        vlie_test_support::write_executable(
            &wrapper,
            format!(
                "#!/bin/sh\n\
                 echo \"JAVA_HOME=$JAVA_HOME $*\" >> \"$(dirname \"$0\")/args.log\"\n\
                 case \"$*\" in *vlieProjectModel*) ;; *) exit 0;; esac\n\
                 if grep -q 'JAVA_VERSION=\"25' \"$JAVA_HOME/release\" 2>/dev/null; then\n\
                   echo 'Could not initialize class org.codehaus.groovy.classgen.Verifier' >&2\n\
                   echo 'BUILD FAILED' >&2\n\
                   exit 1\n\
                 fi\n\
                 mkdir -p .vlie && printf '%s' '{model}' > .vlie/sync-output.json\n"
            ),
        )
        .unwrap();
        tmp
    }

    /// REQ-0996: the Java versions a release runs on are the rows of
    /// Gradle's compatibility table it falls in.
    #[test]
    fn a_gradle_release_runs_on_the_java_versions_its_compatibility_table_gives() {
        let runs_on = |name: &str| {
            GradleRelease::from_distribution(name)
                .unwrap()
                .running_java()
        };
        assert_eq!(runs_on("gradle-4.10.3-bin.zip"), 8..=10);
        assert_eq!(runs_on("gradle-5.5-all.zip"), 8..=12);
        assert_eq!(runs_on("gradle-6.0.1-bin.zip"), 8..=13);
        assert_eq!(runs_on("gradle-8.6-bin.zip"), 8..=21);
        assert_eq!(runs_on("gradle-8.14.6-bin.zip"), 8..=24);
        assert_eq!(runs_on("gradle-9.0.0-bin.zip"), 17..=24);
        assert_eq!(runs_on("gradle-9.1.0-rc-2-all.zip"), 17..=25);
        assert_eq!(runs_on("gradle-9.8-bin.zip"), 17..=27);
        assert_eq!(runs_on("gradle-10.0-bin.zip"), 17..=u32::MAX);
        assert_eq!(GradleRelease::from_distribution("gradle-latest.zip"), None);
    }

    /// A JDK home at `dir/<major>` whose `release` file names Java `major`.
    fn fake_jdk(dir: &Path, major: u32) -> PathBuf {
        let home = dir.join(major.to_string());
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(
            home.join("release"),
            format!("JAVA_VERSION=\"{major}.0.1\"\n"),
        )
        .unwrap();
        home
    }

    /// BUG-0996: Gradle has no configuration cache before 6.6, and Gradle
    /// 6.0.1 fails the model task on the option that turns it off.
    #[cfg(unix)]
    #[test]
    fn a_gradle_before_6_6_is_not_told_to_skip_the_configuration_cache() {
        for (release, skips) in [("6.0.1", false), ("6.6", true), ("8.6", true)] {
            let tmp = fake_gradle_build(release);
            let root = tmp.path().canonicalize().unwrap();
            let jvms = Jvms {
                default: String::new(),
                installed: Vec::new(),
            };
            sync_gradle_on(&root, &SyncOptions::new(root.clone()), &jvms).unwrap();
            let log = std::fs::read_to_string(root.join("args.log")).unwrap();
            assert_eq!(
                log.contains("--no-configuration-cache"),
                skips,
                "Gradle {release} ran with: {log}"
            );
        }
    }

    /// Every model run uses short-lived Gradle and Kotlin JVMs.
    #[test]
    fn a_model_run_leaves_no_daemon_behind() {
        for release in [
            None,
            Some(GradleRelease::new(6, 0)),
            Some(GradleRelease::new(9, 1)),
        ] {
            let options = model_task_options(release);
            for wanted in [
                "--no-daemon",
                "-Pkotlin.compiler.execution.strategy=in-process",
            ] {
                assert!(
                    options.iter().any(|o| o.as_os_str() == wanted),
                    "{release:?} runs with {options:?}, without {wanted}"
                );
            }
        }
    }

    /// The retry must select the included directory even when settings
    /// rename it. A build treating Gradle deprecations as errors must
    /// complete both tasks without writing the outer model.
    #[test]
    fn a_renamed_included_build_runs_its_generators_and_model_without_warnings() {
        let Ok(gradle) = which::which("gradle") else {
            lacks("gradle on PATH", false);
            return;
        };
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let tools = root.join("tools");
        std::fs::create_dir_all(tools.join("sub")).unwrap();
        std::fs::write(
            root.join("settings.gradle"),
            "rootProject.name = 'outer'\nincludeBuild('tools') { name = 'renamed' }",
        )
        .unwrap();
        std::fs::write(tools.join("settings.gradle"), "include 'sub'").unwrap();
        std::fs::write(
            tools.join("build.gradle"),
            r#"allprojects {
                apply plugin: 'java'
                def marker = file('generated.txt')
                tasks.named('vlieGenerate') { doLast { marker.text = 'generated' } }
            }
            dependencies { implementation project(':sub') }"#,
        )
        .unwrap();
        let script = bundled_gradle_init_script().unwrap();
        let output = Command::new(gradle)
            .current_dir(&root)
            .args(script.model_args(None))
            .args(["vlieGenerate", "--offline", "--warning-mode=fail"])
            .arg(format!("-Dvlie.includedBuild={}", tools.display()))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(tools.join("generated.txt").is_file());
        assert!(tools.join("sub/generated.txt").is_file());
        assert!(!root.join(".vlie/sync-output.json").exists());
        let model: ProjectConfig =
            serde_json::from_slice(&std::fs::read(tools.join(".vlie/sync-output.json")).unwrap())
                .unwrap();
        assert_eq!(model.modules.len(), 2);
    }

    /// Syncs a Gradle build and returns its model with the warnings reported.
    fn sync_with_warnings(root: &Path) -> (ProjectConfig, Vec<String>) {
        let warnings = std::sync::Arc::new(parking_lot::Mutex::new(Vec::new()));
        let sink = std::sync::Arc::clone(&warnings);
        let mut options = SyncOptions::new(root.to_path_buf()).with_progress(move |line| {
            sink.lock().push(line.to_owned());
        });
        options.offline = true;
        let config = sync_gradle(root, &options).unwrap();
        let reported = warnings.lock().clone();
        (config, reported)
    }

    fn has_generated_root(config: &ProjectConfig, path: &str) -> bool {
        config
            .modules
            .iter()
            .any(|m| m.source_roots.iter().any(|r| r.path == path && r.generated))
    }

    /// Looking up generator tasks must realize only those tasks: an
    /// unrelated lazily registered task that throws on creation must not
    /// fail `vlieGenerate`, and the generated root is in the model.
    #[test]
    fn a_broken_unrelated_task_does_not_fail_source_generation() {
        if lacks("gradle on PATH", which::which("gradle").is_ok()) {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        std::fs::write(root.join("settings.gradle"), "rootProject.name = 'broken'").unwrap();
        std::fs::write(
            root.join("build.gradle"),
            r#"plugins { id 'java' }
            tasks.register('boom') { throw new GradleException('boom') }
            def gen = tasks.register('genSources') {
                def out = file('build/generated/gen')
                outputs.dir(out)
                doLast { out.mkdirs(); new File(out, 'Gen.java').text = 'class Gen {}' }
            }
            sourceSets.main.java.srcDir(gen)"#,
        )
        .unwrap();
        let (config, warnings) = sync_with_warnings(&root);
        assert!(root.join("build/generated/gen/Gen.java").is_file());
        assert!(has_generated_root(&config, "build/generated/gen"));
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    /// A generator task that throws on creation, found by name, and a
    /// source directory producer that cannot be created, sharing its set
    /// with a working one, each drop only themselves: the other generators run, the model is written, and the
    /// failures are reported by project path and name.
    #[test]
    fn a_generator_that_cannot_be_created_is_reported_and_the_others_run() {
        if lacks("gradle on PATH", which::which("gradle").is_ok()) {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        std::fs::write(root.join("settings.gradle"), "rootProject.name = 'broken'").unwrap();
        std::fs::write(
            root.join("build.gradle"),
            r#"plugins { id 'java' }
            tasks.register('kspKotlin') { throw new GradleException('ksp is broken') }
            tasks.register('kaptKotlin') {
                def out = file('build/generated/kapt')
                outputs.dir(out)
                doLast { out.mkdirs(); new File(out, 'Kapt.java').text = 'class Kapt {}' }
            }
            def good = tasks.register('goodGen') {
                def out = file('build/generated/good')
                outputs.dir(out)
                doLast { out.mkdirs(); new File(out, 'Good.java').text = 'class Good {}' }
            }
            def bad = tasks.register('badGen') { throw new GradleException('gen is broken') }
            sourceSets.main.java.srcDir(good)
            sourceSets.main.java.srcDir(files('build/generated/bad').builtBy(bad))"#,
        )
        .unwrap();
        let (config, warnings) = sync_with_warnings(&root);
        assert!(root.join("build/generated/kapt/Kapt.java").is_file());
        assert!(root.join("build/generated/good/Good.java").is_file());
        assert!(has_generated_root(&config, "build/generated/good"));
        assert!(
            warnings
                .iter()
                .any(|w| w.contains(":kspKotlin") && w.contains("cannot be created")),
            "{warnings:?}"
        );
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("main source set") && w.contains(":badGen")),
            "{warnings:?}"
        );
    }

    /// A generator that cannot be created fails the plan of every compile
    /// task that reads it: of a source set with a processor, and of a
    /// project that compiles against one. Those tasks alone are left out, so
    /// a working generator beside the broken one and a `dependsOn`
    /// prerequisite still run.
    #[test]
    fn a_compile_task_reading_a_broken_generator_is_left_out_of_generation() {
        if lacks("gradle on PATH", which::which("gradle").is_ok()) {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        std::fs::write(
            root.join("settings.gradle"),
            "rootProject.name = 'broken'\ninclude 'app'",
        )
        .unwrap();
        std::fs::write(
            root.join("build.gradle"),
            r#"plugins { id 'java' }
            dependencies { annotationProcessor files('libs/proc.jar') }
            def good = tasks.register('goodGen') {
                def out = file('build/generated/good')
                outputs.dir(out)
                doLast { out.mkdirs(); new File(out, 'Good.java').text = 'class Good {}' }
            }
            def bad = tasks.register('badGen') { throw new GradleException('gen is broken') }
            def stub = tasks.register('extractStub') {
                def out = layout.buildDirectory.file('stub.jar')
                outputs.file(out)
                doLast { out.get().asFile.text = '' }
            }
            tasks.named('compileJava') { dependsOn stub }
            sourceSets.main.java.srcDir(good)
            sourceSets.main.java.srcDir(files('build/generated/bad').builtBy(bad))"#,
        )
        .unwrap();
        std::fs::create_dir_all(root.join("app")).unwrap();
        std::fs::write(
            root.join("app/build.gradle"),
            "plugins { id 'java' }\n\
             dependencies { implementation project(':'); annotationProcessor files('p.jar') }\n",
        )
        .unwrap();
        std::fs::create_dir_all(root.join("libs")).unwrap();
        std::fs::write(root.join("libs/proc.jar"), "").unwrap();
        std::fs::write(root.join("app/p.jar"), "").unwrap();
        let (config, warnings) = sync_with_warnings(&root);
        assert!(
            root.join("build/generated/good/Good.java").is_file(),
            "{warnings:?}"
        );
        assert!(root.join("build/stub.jar").is_file(), "{warnings:?}");
        assert!(has_generated_root(&config, "build/generated/good"));
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("left out task :compileJava") && w.contains(":badGen")),
            "{warnings:?}"
        );
        let distinct: rustc_hash::FxHashSet<&String> = warnings.iter().collect();
        assert_eq!(distinct.len(), warnings.len(), "{warnings:?}");
    }

    /// The retry without native plugins runs the same configuration again,
    /// so it writes the same generator warnings: each is reported once.
    #[cfg(unix)]
    #[test]
    fn the_native_codegen_retry_reports_a_generator_warning_once() {
        let tmp = tempfile::tempdir().unwrap();
        let gradle = tmp.path().join("gradle");
        vlie_test_support::write_executable(
            &gradle,
            "#!/bin/sh\n\
             echo 'vlie-generator-warning: source generator :bad cannot be created' >&2\n\
             case \"$*\" in *vlieSkipNativeCodegen*) exit 0 ;; esac\n\
             echo 'vlie-native-codegen: :generateProto grpc' >&2\n\
             exit 1\n",
        )
        .unwrap();
        let warnings = std::sync::Arc::new(parking_lot::Mutex::new(Vec::new()));
        let sink = std::sync::Arc::clone(&warnings);
        let options = SyncOptions::new(tmp.path().to_path_buf()).with_progress(move |line| {
            sink.lock().push(line.to_owned());
        });
        let mut args = vec![PathBuf::from("vlieProjectModel")];
        let mut gen_state = GenerationState::default();
        for _ in 0..2 {
            run_generation(&gradle, &mut args, tmp.path(), "", &options, &mut gen_state).unwrap();
        }
        let warnings = warnings.lock();
        let generator = warnings.iter().filter(|w| w.contains(":bad")).count();
        assert_eq!(generator, 1, "{warnings:?}");
        assert!(gen_state.outcome.failed_modules.contains(&":".to_owned()));
        assert!(
            gen_state
                .outcome
                .failed_compilations
                .contains(&(":".to_owned(), "main".to_owned())),
            "missing protoc plugin retry must keep the affected compilation marked incomplete: {:?}",
            gen_state.outcome
        );
    }

    /// Recovery must preserve a complete model for promotion and must
    /// never treat a read failure as a malformed model to delete.
    #[test]
    fn interrupted_sync_preserves_complete_and_unreadable_output() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("sync-output.json");
        let options = SyncOptions::new(tmp.path().to_path_buf());
        assert!(recover_interrupted(&path, &options).unwrap().is_none());
        let mut model = empty_project_config();
        model.modules.push(module(":app", "app"));
        std::fs::write(&path, serde_json::to_vec(&model).unwrap()).unwrap();
        let (recovered, outcome) = recover_interrupted(&path, &options).unwrap().unwrap();
        assert_eq!(recovered.modules[0].id, ":app");
        assert!(outcome.is_empty());
        assert!(path.is_file());

        assert!(matches!(
            recover_interrupted(tmp.path(), &options),
            Err(SyncError::IoError(_))
        ));
        assert!(path.is_file());
    }

    /// An included build can have no standalone verification metadata for
    /// plugins that the enclosing build already verifies.
    #[cfg(unix)]
    #[test]
    fn verification_retry_uses_the_enclosing_build_for_both_tasks() {
        for (release, interrupted, retry) in [
            ("6.1", false, false),
            ("6.2", false, true),
            ("6.2", true, true),
            ("latest", false, true),
        ] {
            let tmp = fake_gradle_build(release);
            let root = tmp.path().canonicalize().unwrap();
            let nested = root.join("tools");
            std::fs::create_dir(&nested).unwrap();
            // A truncated model from an interrupted sync must not count
            // as output from the standalone run and prevent the retry.
            if interrupted {
                std::fs::create_dir(nested.join(".vlie")).unwrap();
                std::fs::write(nested.join(".vlie/sync-output.json"), "{").unwrap();
            }
            std::fs::write(root.join("gradle/verification-metadata.xml"), "").unwrap();
            let model = serde_json::to_string(&empty_project_config()).unwrap();
            vlie_test_support::write_executable(
                root.join("gradlew"),
                format!(
                    r#"#!/bin/sh
echo "$PWD $*" >> "$(dirname "$0")/args.log"
case "$PWD" in
    */tools)
        echo "Dependency verification failed for configuration ':classpath'" >&2
        exit 1 ;;
esac
case "$*" in
    *vlieProjectModel*) mkdir -p tools/.vlie && printf '%s' '{model}' > tools/.vlie/sync-output.json
        exit 1 ;;
esac
"#
                ),
            )
            .unwrap();
            let jvms = Jvms {
                default: String::new(),
                installed: Vec::new(),
            };
            let options = SyncOptions::new(root.clone()).offline();
            let result = sync_gradle_on(&nested, &options, &jvms);
            let log = std::fs::read_to_string(root.join("args.log")).unwrap();
            assert_eq!(
                result.is_ok(),
                retry,
                "Gradle {release}, interrupted={interrupted}: {result:?}, {log}"
            );
            let calls: Vec<_> = log.lines().collect();
            assert_eq!(calls.len(), if retry { 4 } else { 2 }, "{log}");
            assert!(
                calls
                    .iter()
                    .all(|c| c.contains("--offline") && c.contains("--no-daemon"))
            );
            assert!(!log.contains("--dependency-verification"), "{log}");
            if retry {
                let target = format!("-Dvlie.includedBuild={}", nested.display());
                assert!(calls[2..].iter().all(|c| c.contains(&target)));
                assert!(calls[2].contains("vlieGenerate") && calls[2].contains("--continue"));
                assert!(calls[3].contains("vlieProjectModel"));
                assert!(nested.join(".vlie/project.json").is_file());
                assert!(!root.join(".vlie/project.json").exists());
            }
        }
    }

    /// A rejected plugin can be buried under startup warnings. Keep the
    /// failure in the nested build report and clean up even on that path.
    #[cfg(unix)]
    #[test]
    fn nested_verification_failure_preserves_the_outer_model_and_stops_gradle() {
        let tmp = fake_gradle_build("8.14");
        let root = tmp.path().canonicalize().unwrap();
        let nested = root.join("tools");
        std::fs::create_dir(&nested).unwrap();
        std::fs::write(nested.join("settings.gradle"), "").unwrap();
        vlie_test_support::write_executable(
            root.join("gradlew"),
            r#"#!/bin/sh
echo "$*" >> args.log
for arg in "$@"; do
    case "$arg" in -Dorg.gradle.daemon.registry.base=*) mkdir -p "${arg#*=}" ;; esac
done
for i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20; do echo warning >&2; done
echo "Dependency verification failed for configuration ':classpath'" >&2
echo 'BUILD FAILED' >&2
exit 1
"#,
        )
        .unwrap();
        let mut outer = empty_project_config();
        outer.modules.push(module(":app", "app"));
        outer.included_builds.push("tools".into());
        let mut options =
            SyncOptions::new(root.clone()).with_trust_policy(crate::TrustPolicy::ClientTrusted);
        options
            .settings
            .gradle
            .properties
            .insert("feature".into(), "enabled".into());
        options
            .settings
            .gradle
            .init_scripts
            .push("setup.gradle".into());
        let mut flight = super::super::InFlight::starting();
        super::super::nested::merge_nested_builds(&root, &mut outer, &options, &mut flight)
            .unwrap();
        assert_eq!(outer.modules[0].id, ":app");
        assert_eq!(outer.failed_builds.len(), 1);
        assert_eq!(outer.failed_builds[0].path, "tools");
        assert!(
            outer.failed_builds[0]
                .error
                .contains("Dependency verification failed")
        );
        let log = std::fs::read_to_string(nested.join("args.log")).unwrap();
        let registry = log
            .split_whitespace()
            .find(|arg| arg.starts_with("-Dorg.gradle.daemon.registry.base="))
            .unwrap();
        assert!(log.lines().all(|line| line.contains(registry)));
        let cleanup: Vec<_> = log.lines().last().unwrap().split_whitespace().collect();
        assert!(cleanup.windows(2).any(|args| args == ["--stop", "--quiet"]));
        assert!(log.lines().next().unwrap().contains("-Pfeature=enabled"));
        assert!(log.lines().next().unwrap().contains("--init-script"));
        assert!(!cleanup.contains(&"-Pfeature=enabled"));
        assert!(!cleanup.contains(&"--init-script"));
        assert!(!log.contains("--dependency-verification"), "{log}");
    }

    /// REQ-0996: Gradle 6.0.1 runs on Java 8 to 13, so the model task that
    /// fails on Java 25 runs again on the newest installed JDK in that range,
    /// and its source generators run on that JDK before it.
    #[cfg(unix)]
    #[test]
    fn a_gradle_failing_on_a_jvm_it_does_not_run_on_runs_again_on_one_it_does() {
        let tmp = fake_gradle_build("6.0.1");
        let root = tmp.path().canonicalize().unwrap();
        let jdks = tempfile::TempDir::new().unwrap();
        let installs = jdks.path().canonicalize().unwrap();
        let java25 = installs.join("jdk-25");
        let java11 = installs.join("jdk-11");
        let jre11 = installs.join("jre-11");
        for (home, version) in [
            (&java25, "25.0.1"),
            (&java11, "11.0.1"),
            (&jre11, "11.0.1"),
            (&installs.join("jdk-8"), "1.8.0_402"),
            (&installs.join("jdk-17"), "17.0.1"),
        ] {
            write_discovery_jdk(home, version, JAVA);
        }
        std::fs::remove_file(jre11.join("bin/javac")).unwrap();
        let jvms = Jvms {
            default: java25.to_string_lossy().into_owned(),
            installed: discover_java_installations_under(&[installs], []),
        };
        sync_gradle_on(&root, &SyncOptions::new(root.clone()), &jvms).unwrap();
        let log = std::fs::read_to_string(root.join("args.log")).unwrap();
        assert!(
            !log.contains(jre11.to_str().unwrap()),
            "JRE advertised: {log}"
        );
        let last_two: Vec<&str> = log.lines().rev().take(2).collect();
        let on_11 = format!("JAVA_HOME={} ", java11.display());
        assert!(
            last_two[0].starts_with(&on_11) && last_two[0].contains("vlieProjectModel"),
            "the model task ran last on Java 11: {log}"
        );
        assert!(
            last_two[1].starts_with(&on_11) && last_two[1].contains("vlieGenerate"),
            "the generators ran on Java 11 before it: {log}"
        );
    }

    /// REQ-8699: an explicit minimum JVM failure retries the model and
    /// generation on the smallest discovered JDK that meets the minimum.
    #[cfg(unix)]
    #[test]
    fn a_gradle_needing_a_newer_jvm_retries_on_the_smallest_discovered_jdk() {
        let tmp = fake_gradle_build("9.8");
        let root = tmp.path().canonicalize().unwrap();
        let model = serde_json::to_string(&empty_project_config()).unwrap();
        std::fs::write(
            root.join("gradlew"),
            format!(
                r#"#!/bin/sh
echo "JAVA_HOME=$JAVA_HOME $*" >> args.log
case "$*" in *vlieProjectModel*) ;; *) exit 0;; esac
if grep -q 'JAVA_VERSION="21' "$JAVA_HOME/release"; then
    echo 'Dependency requires at least JVM runtime version 25. This build uses a Java 21 JVM.' >&2
    exit 1
fi
mkdir -p .vlie && printf '%s' '{model}' > .vlie/sync-output.json
"#,
            ),
        )
        .unwrap();
        let jdks = tempfile::TempDir::new().unwrap();
        let installs = jdks.path().canonicalize().unwrap();
        let java21 = installs.join("jdk-21");
        let jre25 = installs.join("jre-25");
        let java26 = installs.join("jdk-26");
        for (home, version) in [
            (&java21, "21.0.1"),
            (&jre25, "25.0.1"),
            (&java26, "26.0.1"),
            (&installs.join("jdk-27"), "27.0.1"),
        ] {
            write_discovery_jdk(home, version, JAVA);
        }
        std::fs::remove_file(jre25.join("bin/javac")).unwrap();
        let jvms = Jvms {
            default: java21.to_string_lossy().into_owned(),
            installed: discover_java_installations_under(&[installs], []),
        };
        sync_gradle_on(&root, &SyncOptions::new(root.clone()), &jvms).unwrap();
        let log = std::fs::read_to_string(root.join("args.log")).unwrap();
        assert!(
            !log.contains(jre25.to_str().unwrap()),
            "JRE advertised: {log}"
        );
        let model_calls: Vec<_> = log
            .lines()
            .filter(|line| line.contains("vlieProjectModel"))
            .collect();
        assert_eq!(model_calls.len(), 2, "{log}");
        assert!(
            model_calls[0].starts_with(&format!("JAVA_HOME={} ", java21.display())),
            "{log}"
        );
        let on_26 = format!("JAVA_HOME={} ", java26.display());
        assert!(model_calls[1].starts_with(&on_26), "{log}");
        let generation_calls: Vec<_> = log
            .lines()
            .filter(|line| line.contains("vlieGenerate"))
            .collect();
        assert!(
            generation_calls.last().unwrap().starts_with(&on_26),
            "{log}"
        );
    }

    /// BUG-1020, REQ-0996: Gradle 7.4 runs on Java 8 to 17. When JAVA_HOME is
    /// Java 25 and intermediate unsupported JDKs (24, 21) are also installed,
    /// `Unsupported class file major version` must jump directly to Java 17
    /// instead of stepping down 25 -> 24 -> 21 and failing.
    #[cfg(unix)]
    #[test]
    fn a_gradle_with_unsupported_class_major_jumps_to_release_supported_jdk() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path();
        let properties = root.join("gradle/wrapper/gradle-wrapper.properties");
        std::fs::create_dir_all(properties.parent().unwrap()).unwrap();
        std::fs::write(
            &properties,
            "distributionUrl=https\\://services.gradle.org/distributions/gradle-7.4-bin.zip\n",
        )
        .unwrap();
        let model = serde_json::to_string(&empty_project_config()).unwrap();
        let wrapper = root.join("gradlew");
        vlie_test_support::write_executable(
            &wrapper,
            format!(
                "#!/bin/sh\n\
                 echo \"JAVA_HOME=$JAVA_HOME $*\" >> \"$(dirname \"$0\")/args.log\"\n\
                 ver=$(sed -n 's/^JAVA_VERSION=\"\\([0-9]*\\).*/\\1/p' \"$JAVA_HOME/release\" 2>/dev/null)\n\
                 if [ -n \"$ver\" ] && [ \"$ver\" -gt 17 ]; then\n\
                   major=$((ver + 44))\n\
                   echo \"BUG! exception in phase 'semantic analysis' Unsupported class file major version $major\" >&2\n\
                   echo 'BUILD FAILED' >&2\n\
                   exit 1\n\
                 fi\n\
                 case \"$*\" in *vlieProjectModel*) mkdir -p .vlie && printf '%s' '{model}' > .vlie/sync-output.json ;; esac\n"
            ),
        )
        .unwrap();

        let root = root.canonicalize().unwrap();
        let jdks = tempfile::TempDir::new().unwrap();
        let java8 = fake_jdk(jdks.path(), 8);
        let java11 = fake_jdk(jdks.path(), 11);
        let java17 = fake_jdk(jdks.path(), 17);
        let java21 = fake_jdk(jdks.path(), 21);
        let java24 = fake_jdk(jdks.path(), 24);
        let java25 = fake_jdk(jdks.path(), 25);
        let jvms = Jvms {
            default: java25.to_string_lossy().into_owned(),
            installed: vec![java8, java11, java17.clone(), java21, java24, java25],
        };

        sync_gradle_on(&root, &SyncOptions::new(root.clone()), &jvms).unwrap();
        let log = std::fs::read_to_string(root.join("args.log")).unwrap();
        let last_two: Vec<&str> = log.lines().rev().take(2).collect();
        let on_17 = format!("JAVA_HOME={} ", java17.display());
        assert!(
            last_two[0].starts_with(&on_17) && last_two[0].contains("vlieProjectModel"),
            "the model task must run on Java 17: {log}"
        );
        assert!(
            last_two[1].starts_with(&on_17) && last_two[1].contains("vlieGenerate"),
            "the generators must run on Java 17 before it: {log}"
        );
    }

    /// Regression test: a JDK installed under a `mise`-managed home directory
    /// must be discoverable for advertising to Gradle's toolchain resolution
    /// — without this, a project requesting a Java language version other
    /// The retry only fires on Gradle's own explicit message, so an unrelated
    /// failure never causes a speculative re-run on a different JDK.
    /// ADR-0606: the sync records a compile task forked to a
    /// `forkOptions.executable`, and keeps the class name its arguments
    /// pass. Needs `gradle` on `PATH`.
    #[test]
    fn a_forked_compile_task_is_recorded_with_its_operands() {
        if lacks("gradle on PATH", which::which("gradle").is_ok()) {
            return;
        }
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let write = |p: &str, text: &str| {
            let path = root.join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write("settings.gradle", "rootProject.name = 'p'\n");
        write(
            "build.gradle",
            "plugins { id 'java' }\n\
             tasks.named('compileJava') {\n\
               options.fork = true\n\
               options.forkOptions.executable = '/opt/jdk/bin/javac'\n\
               options.compilerArgs << 'p.A'\n\
             }\n",
        );
        write("src/main/java/p/A.java", "package p; class A {}\n");

        let mut options = SyncOptions::new(root.clone());
        options.offline = true;
        let config = sync_gradle(&root, &options).unwrap();
        let main = config.modules[0]
            .compilations
            .iter()
            .find(|c| c.name == "main")
            .unwrap();
        assert!(main.java_compiler_command_line);
        let args = main.java_compiler_args.as_deref().unwrap();
        assert_eq!(args.first().map(String::as_str), Some("p.A"), "{args:?}");
    }

    /// ADR-0606: a compile forked to an executable runs javac's command
    /// line, so the class name operands its arguments hold stay; one run
    /// through the compiler API loses them.
    #[test]
    fn a_command_line_compile_keeps_its_class_name_operands() {
        let mut config: ProjectConfig = serde_json::from_str(
            r#"{"version": 2, "modules": [
              {"id": ":api", "source_roots": [],
               "compiler": {"java_compiler_args": ["-proc:full", "p.A"]},
               "compilations": [{"name": "main", "source_roots": [], "scopes": [],
                 "java_compiler_args": ["-proc:full", "p.A"]}]},
              {"id": ":forked", "source_roots": [],
               "compiler": {"java_compiler_args": ["-proc:full", "p.A"],
                 "java_compiler_command_line": true},
               "compilations": [{"name": "main", "source_roots": [], "scopes": [],
                 "java_compiler_args": ["-proc:full", "p.A"],
                 "java_compiler_command_line": true}]}]}"#,
        )
        .unwrap();
        drop_javac_operands(&mut config);
        let args = |module: &ModuleConfig| {
            (
                module.compiler.as_ref().unwrap().java_compiler_args.clone(),
                module.compilations[0].java_compiler_args.clone().unwrap(),
            )
        };
        assert_eq!(
            args(&config.modules[0]),
            (
                vec!["-proc:full".to_string()],
                vec!["-proc:full".to_string()]
            )
        );
        let kept = vec!["-proc:full".to_string(), "p.A".to_string()];
        assert_eq!(args(&config.modules[1]), (kept.clone(), kept));
    }

    /// A build at source 8 with no toolchain compiles on JDK 8, where
    /// `javax.annotation` exists, not on the newer JVM Gradle runs on.
    #[test]
    fn a_source_8_compilation_on_the_gradle_jvm_takes_the_installed_jdk_8() {
        let jdks = tempfile::TempDir::new().unwrap();
        let java8 = fake_jdk(jdks.path(), 8);
        let java17 = fake_jdk(jdks.path(), 17);
        let gradle_jvm = java17.to_string_lossy().into_owned();
        let toolchain = jdks.path().join("toolchain");
        let compilation = |name: &str, extra: &str, home: &str| {
            format!(
                r#"{{"name": "{name}", "source_roots": [], "scopes": [],
                   "java_home": "{home}" {extra}}}"#
            )
        };
        let json = format!(
            r#"{{"version": 3, "modules": [{{"id": ":m", "source_roots": [], "compilations": [{}, {}, {}, {}, {}]}}]}}"#,
            compilation("legacy", r#", "java_source": 8"#, &gradle_jvm),
            compilation("modern", r#", "java_source": 11"#, &gradle_jvm),
            compilation("release", r#", "java_release": 8"#, &gradle_jvm),
            compilation(
                "toolchain",
                r#", "java_source": 8"#,
                &toolchain.to_string_lossy()
            ),
            compilation("unset", "", &gradle_jvm),
        );
        let mut config: ProjectConfig = serde_json::from_str(&json).unwrap();
        pin_legacy_source_platform(&mut config, &gradle_jvm, &[java17, java8.clone()]);
        let homes: Vec<_> = config.modules[0]
            .compilations
            .iter()
            .map(|c| c.java_home.clone().unwrap())
            .collect();
        assert_eq!(homes[0], java8.to_string_lossy());
        assert_eq!(homes[1], gradle_jvm);
        assert_eq!(homes[2], gradle_jvm);
        assert_eq!(homes[3], toolchain.to_string_lossy());
        assert_eq!(homes[4], gradle_jvm);

        pin_legacy_source_platform(&mut config, &gradle_jvm, &[]);
        assert_eq!(
            config.modules[0].compilations[1].java_home.as_deref(),
            Some(gradle_jvm.as_str())
        );
    }

    #[test]
    fn required_jvm_major_reads_gradles_message() {
        let stderr = "> Could not resolve io.micronaut.build.internal:micronaut-gradle-plugins:8.0.0.\n   \
                      > Dependency requires at least JVM runtime version 25. This build uses a Java 21 JVM.";
        assert_eq!(required_jvm_major(stderr), Some(25));
    }

    #[test]
    fn unsupported_class_major_reads_gradles_message() {
        let stderr = "BUG! exception in phase 'semantic analysis' in source unit \
                      '_BuildScript_' Unsupported class file major version 69";
        assert_eq!(unsupported_class_major(stderr), Some(69));
        assert_eq!(unsupported_class_major("BUILD FAILED"), None);
    }

    #[test]
    fn required_jvm_major_is_none_for_other_failures() {
        assert_eq!(
            required_jvm_major("BUILD FAILED\nCould not resolve all artifacts"),
            None
        );
        assert_eq!(required_jvm_major(""), None);
    }

    /// The init script's warnings reach the sync's report once each, and
    /// the generators it found with a missing protoc plugin come from its
    /// own lines, never from what a failing task printed.
    #[test]
    fn the_init_scripts_lines_are_read_by_their_prefix() {
        let stderr = "vlie-warning: :a resolves from JCenter\n\
                      FAILURE: CppCompile failed\n\
                      vlie-warning: :a resolves from JCenter\n\
                      vlie-native-codegen: :grpc:generateProto java_plugin\n\
                      vlie-warning: :b resolves from JCenter\n\
                      vlie-generator-warning: source generator :a cannot be created\n\
                      vlie-generator-warning: source generator :a cannot be created\n";
        assert_eq!(
            prefixed_lines(stderr, "vlie-generator-warning: "),
            ["source generator :a cannot be created"]
        );
        let failure = "* What went wrong:\n\
                       Could not determine the dependencies of task ':app:compileJava'.\n\
                       > Could not create task ':app:badGen'.\n";
        assert_eq!(
            generation::unplannable_task(failure),
            Some((":app:compileJava", "Could not create task ':app:badGen'."))
        );
        assert_eq!(
            generation::unplannable_task(
                "Could not determine the dependencies of task ':vlieGenerate'."
            ),
            None
        );
        assert_eq!(generation::unplannable_task(stderr), None);
        assert_eq!(
            build_warnings(stderr),
            [":a resolves from JCenter", ":b resolves from JCenter"]
        );
        assert_eq!(
            missing_protoc_plugins(stderr),
            [":grpc:generateProto java_plugin"]
        );
        assert!(missing_protoc_plugins("> Task :x:linkRelease FAILED\nCppCompile").is_empty());
    }

    /// Java's own numbering changed at 9: `1.8.0_402` is major 8.
    #[test]
    fn jdk_feature_handles_both_numbering_schemes() {
        let dir = tempfile::tempdir().unwrap();
        let write = |version: &str| {
            std::fs::write(
                dir.path().join("release"),
                format!("JAVA_VERSION=\"{version}\"\nOTHER=x\n"),
            )
            .unwrap();
        };
        write("21.0.2");
        assert_eq!(jdk_feature_version(dir.path()), Some(21));
        write("25");
        assert_eq!(jdk_feature_version(dir.path()), Some(25));
        write("1.8.0_402");
        assert_eq!(jdk_feature_version(dir.path()), Some(8));
    }

    #[test]
    fn jdk_feature_is_none_without_a_release_file() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(jdk_feature_version(dir.path()), None);
    }

    /// Gradle reads the paths of installed JDKs from a system property since
    /// 9.2, and from a project property before.
    #[test]
    fn toolchain_paths_are_a_system_property_where_gradle_reads_one() {
        let installed = [PathBuf::from("/a"), PathBuf::from("/b")];
        for (release, flag) in [
            (None, "-P"),
            (Some(GradleRelease::new(9, 1)), "-P"),
            (Some(GradleRelease::new(9, 2)), "-D"),
            (Some(GradleRelease::new(10, 0)), "-D"),
        ] {
            assert_eq!(
                toolchain_paths_arg(release, &installed),
                Some(format!("{flag}org.gradle.java.installations.paths=/a,/b").into()),
            );
        }
        assert_eq!(toolchain_paths_arg(None, &[]), None);
    }

    const JAVA: &str = if cfg!(windows) { "java.exe" } else { "java" };

    fn write_discovery_jdk(home: &Path, version: &str, launcher: &str) {
        let compiler = if launcher == "java.exe" {
            "javac.exe"
        } else {
            "javac"
        };
        let bin = home.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join(launcher), "").unwrap();
        std::fs::write(bin.join(compiler), "").unwrap();
        std::fs::write(
            home.join("release"),
            format!("JAVA_VERSION=\"{version}\"\n"),
        )
        .unwrap();
    }

    /// A JDK mise installed is found: without it, a build asking for a toolchain
    /// other than the one on `JAVA_HOME` could not be satisfied from an
    /// installed JDK, so Gradle failed or tried to download one.
    #[test]
    fn discover_java_installations_finds_a_mise_managed_jdk() {
        let tmp = tempfile::TempDir::new().unwrap();
        let jdk_dir = tmp.path().join("installs/java/25.0.2");
        write_discovery_jdk(&jdk_dir, "25.0.2", JAVA);

        let found = discover_java_installations_under(&[tmp.path().join("installs/java")], []);
        let real = jdk_dir.canonicalize().unwrap();
        assert_eq!(found, vec![crate::trust::strip_verbatim_prefix(&real)]);
    }

    /// A JDK installed by SDKMAN must be available to Gradle's JVM retry
    /// even when mise has no Java installations.
    #[cfg(unix)]
    #[test]
    fn discover_java_installations_finds_an_sdkman_jdk() {
        const CHILD_HOME: &str = "VLIE_TEST_GRADLE_SDKMAN_HOME";
        if let Some(home) = std::env::var_os(CHILD_HOME) {
            let jdk = PathBuf::from(home)
                .join(".sdkman/candidates/java/25.0.2-tem")
                .canonicalize()
                .unwrap();
            let found = discover_java_installations();
            assert!(
                found.contains(&jdk),
                "SDKMAN JDK {jdk:?} missing from {found:?}"
            );
            return;
        }

        let tmp = tempfile::TempDir::new().unwrap();
        let home = tmp.path();
        let jdk = home.join(".sdkman/candidates/java/25.0.2-tem");
        write_discovery_jdk(&jdk, "25.0.2", JAVA);

        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "sync::gradle::tests::discover_java_installations_finds_an_sdkman_jdk",
                "--nocapture",
            ])
            .env(CHILD_HOME, home)
            .env("HOME", home)
            .env("SDKMAN_DIR", home.join(".sdkman"))
            .env("MISE_DATA_DIR", home.join("mise"))
            .env_remove("JAVA_HOME")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    /// System and managed installations supply the same retry candidates on
    /// every host, including bundle layouts and Windows launchers.
    #[test]
    fn discover_java_installations_covers_host_layouts_in_version_order() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path();
        let linux = root.join("usr/lib/jvm");
        let mac = root.join("Library/Java/JavaVirtualMachines");
        let program_files = root.join("Program Files");
        let home = root.join("home");
        let mise = root.join("custom-mise");
        let installations = [
            (linux.join("jdk-8"), "1.8.0_402", "java"),
            (home.join(".sdkman/candidates/java/11"), "11.0.2", "java"),
            (
                program_files.join("Eclipse Adoptium/jdk-17"),
                "17.0.1",
                "java.exe",
            ),
            (mac.join("jdk-21.jdk/Contents/Home"), "21.0.2", "java"),
            (mise.join("installs/java/25"), "25.0.2", "java"),
            (root.join("explicit-jdk"), "26.0.1", "java"),
            (root.join("path-jdk"), "27.0.1", "java"),
        ];
        for (jdk, version, launcher) in &installations {
            write_discovery_jdk(jdk, version, launcher);
        }
        std::fs::create_dir_all(linux.join("incomplete-jdk/bin")).unwrap();
        let embedded_jre = installations[0].0.join("jre/bin");
        std::fs::create_dir_all(&embedded_jre).unwrap();
        std::fs::write(embedded_jre.join("java"), "").unwrap();

        let mut roots = vlie_common::jdk::system_install_roots(&[linux, mac], &[program_files]);
        roots.push(installations[0].0.clone());
        roots.extend(managed_java_roots(Some(&home), |name| {
            (name == "MISE_DATA_DIR").then(|| mise.clone().into_os_string())
        }));
        let path = std::env::join_paths([installations[6].0.join("bin")]).unwrap();
        let on_path = vlie_common::jdk::java_home_on_path(&path).unwrap();
        let found = discover_java_installations_under(
            &roots,
            [
                installations[5].0.clone(),
                on_path,
                installations[0].0.clone(),
            ],
        );
        let expected: Vec<_> = installations
            .iter()
            .map(|(jdk, _, _)| crate::trust::strip_verbatim_prefix(&jdk.canonicalize().unwrap()))
            .collect();
        assert_eq!(found, expected);
        assert_eq!(java_home_at_least(&found, 20), Some(expected[3].clone()));
        assert_eq!(java_home_below(&found, 21), Some(expected[2].clone()));
    }

    /// A launcher stub (even with a javac stub) has no versioned compiler
    /// home. A directory named javac is also insufficient.
    #[test]
    fn discover_java_installations_rejects_path_stubs_and_invalid_compilers() {
        let tmp = tempfile::TempDir::new().unwrap();
        let usr = tmp.path().join("usr");
        let bin = usr.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("java"), "").unwrap();
        std::fs::write(bin.join("javac"), "").unwrap();
        let path = std::env::join_paths([&bin]).unwrap();
        let home = vlie_common::jdk::java_home_on_path(&path).unwrap();
        assert!(discover_java_installations_under(&[], [home.clone()]).is_empty());
        std::fs::write(usr.join("release"), "JAVA_VERSION=unknown\n").unwrap();
        assert!(discover_java_installations_under(&[], [home.clone()]).is_empty());
        std::fs::write(usr.join("release"), "JAVA_VERSION=\"21\"\n").unwrap();
        std::fs::remove_file(bin.join("javac")).unwrap();
        std::fs::create_dir(bin.join("javac")).unwrap();
        assert!(discover_java_installations_under(&[], [home]).is_empty());
    }

    /// The PATH launcher of Java 8 can live below its nested runtime even
    /// for a JDK outside all scanned installation roots.
    #[test]
    fn discover_java_installations_resolves_nested_java_8_path_launcher() {
        let tmp = tempfile::TempDir::new().unwrap();
        let jdk = tmp.path().join("custom-jdk");
        write_discovery_jdk(&jdk, "1.8.0_402", JAVA);
        let runtime_bin = jdk.join("jre/bin");
        std::fs::create_dir_all(&runtime_bin).unwrap();
        std::fs::write(runtime_bin.join(JAVA), "").unwrap();
        let path = std::env::join_paths([runtime_bin]).unwrap();
        let home = vlie_common::jdk::java_home_on_path(&path).unwrap();
        assert_eq!(
            discover_java_installations_under(&[], [home]),
            vec![crate::trust::strip_verbatim_prefix(
                &jdk.canonicalize().unwrap()
            )]
        );
    }

    /// The XDG mise data directory is searched even without MISE_DATA_DIR.
    #[test]
    fn discover_java_installations_finds_mise_under_xdg_data_home() {
        let tmp = tempfile::TempDir::new().unwrap();
        let data = tmp.path().join("data");
        let jdk = data.join("mise/installs/java/21");
        write_discovery_jdk(&jdk, "21.0.2", JAVA);
        for home in [Some(tmp.path()), None] {
            let roots = managed_java_roots(home, |name| {
                (name == "XDG_DATA_HOME").then(|| data.clone().into_os_string())
            });
            assert_eq!(
                discover_java_installations_under(&roots, []),
                vec![crate::trust::strip_verbatim_prefix(
                    &jdk.canonicalize().unwrap()
                )]
            );
        }
    }

    /// A version-alias entry (`mise` symlinks `21`/`21.0`/`21.0.2` to the same
    /// real install) must be deduplicated to one canonical path, not reported
    /// as several distinct candidates.
    #[test]
    fn discover_java_installations_deduplicates_version_alias_symlinks() {
        let tmp = tempfile::TempDir::new().unwrap();
        let real_jdk = tmp.path().join("installs/java/21.0.2");
        write_discovery_jdk(&real_jdk, "21.0.2", JAVA);
        #[cfg(unix)]
        {
            let java_dir = tmp.path().join("installs/java");
            std::os::unix::fs::symlink(&real_jdk, java_dir.join("21")).unwrap();
            std::os::unix::fs::symlink(&real_jdk, java_dir.join("21.0")).unwrap();
        }

        let found = discover_java_installations_under(&[tmp.path().join("installs/java")], []);
        let real = real_jdk.canonicalize().unwrap();
        assert_eq!(found, vec![crate::trust::strip_verbatim_prefix(&real)]);
    }

    /// `mise` moves its installs with `MISE_DATA_DIR` and keeps them outside
    /// `~/.local/share` on Windows, where a build that needs another JDK or
    /// Gradle found none of them.
    #[test]
    fn mise_installs_are_looked_up_where_mise_keeps_them() {
        let dir = |vars: &[(&str, &str)]| {
            retry::mise_data_dir_from(Some(Path::new("home")), |name| {
                let value = vars.iter().find(|(key, _)| *key == name)?.1;
                Some(value.into())
            })
            .unwrap()
        };
        let xdg = ("XDG_DATA_HOME", "xdg");
        let local = ("LOCALAPPDATA", "local");
        assert_eq!(
            dir(&[("MISE_DATA_DIR", "own"), xdg, local]),
            Path::new("own")
        );
        assert_eq!(
            dir(&[("MISE_DATA_DIR", ""), xdg, local]),
            Path::new("xdg/mise")
        );
        let expected = if cfg!(windows) {
            "local/mise"
        } else {
            "home/.local/share/mise"
        };
        assert_eq!(dir(&[local]), Path::new(expected));
        assert_eq!(dir(&[]), Path::new("home/.local/share/mise"));
    }

    /// No `mise` Java installs at all (or no known home directory) is not an
    /// error — callers must treat it as "nothing extra to advertise".
    #[test]
    fn discover_java_installations_is_empty_when_mise_has_no_java_installs() {
        let tmp = tempfile::TempDir::new().unwrap();
        assert!(
            discover_java_installations_under(&[tmp.path().join("installs/java")], []).is_empty()
        );
    }

    #[test]
    fn gradle_init_script_extracts_android_agp_subprojects() {
        let script = bundled_gradle_init_script().unwrap();
        let text = std::fs::read_to_string(script.path()).unwrap();
        assert!(
            text.contains("proj.extensions.findByName('android')"),
            "Gradle init script must detect AGP android extension"
        );
        assert!(
            text.contains("androidExt.bootClasspath"),
            "Gradle init script must extract android.bootClasspath (android.jar)"
        );
        assert!(
            text.contains("libraryVariants"),
            "Gradle init script must extract AGP libraryVariants classpaths"
        );
    }

    /// The init script reads protoc plugins once every project is evaluated,
    /// after a build's `generateProtoTasks` added them, follows a dependency
    /// given as a task provider, reads only the tasks below each dependency
    /// and leaves a placeholder for a declared input; it picks an Android
    /// platform by a total order, the plain platform over its extensions.
    #[test]
    fn gradle_init_script_reads_protoc_plugins_after_evaluation() {
        let script = bundled_gradle_init_script().unwrap();
        let text = std::fs::read_to_string(script.path()).unwrap();
        let evaluated = text.find("gradle.projectsEvaluated {").unwrap();
        let detected = text.find("vlieMissingProtocPlugins(p, t)").unwrap();
        assert!(evaluated < detected, "detection must run after evaluation");
        assert!(
            !text.contains("p.tasks.each"),
            "no task of the build is realized wholesale"
        );
        assert!(text.contains("dep instanceof org.gradle.api.provider.Provider"));
        assert!(text.contains("taskDependencies.getDependencies(next)"));
        assert!(text.contains("file.createNewFile()"));
        assert!(text.contains("file.length() == 0"));
        assert!(text.contains("installed.max(platformOrder as Comparator)"));
        assert!(!text.contains("installed.max(apiLevel)"));
    }

    /// Every module the init script writes carries the group and artifact
    /// it publishes under, so a nested Maven build's dependency can name it.
    #[test]
    fn gradle_init_script_writes_module_coordinates() {
        let script = bundled_gradle_init_script().unwrap();
        let text = std::fs::read_to_string(script.path()).unwrap();
        assert!(text.contains("coordinates: coordinatesOf(proj)"));
        for source in ["publishing", "archivesName", "archivesBaseName", "p.group"] {
            assert!(
                text.contains(source),
                "the init script must read a module's coordinates from {source}"
            );
        }
    }

    /// REQ-9985: on Gradle releases where `JavaCompile.javaCompiler` is empty
    /// without an explicit toolchain (Gradle 6.7–7.x, such as functionaljava's
    /// Gradle 7.4 running on JDK 17), a compilation must still record the JDK
    /// home whose javac compiles it (`forkOptions.javaHome` if set, otherwise
    /// the JVM running Gradle).
    #[test]
    fn compile_task_without_toolchain_records_the_jdk_that_compiles() {
        if lacks("gradle on PATH", which::which("gradle").is_ok()) {
            return;
        }
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let fake_jdk = root.join("custom-jdk");
        std::fs::create_dir_all(fake_jdk.join("bin")).unwrap();
        let exec_jdk = root.join("exec-jdk");
        std::fs::create_dir_all(exec_jdk.join("bin")).unwrap();
        std::fs::write(exec_jdk.join("bin/javac"), "").unwrap();
        let write = |p: &str, text: &str| {
            let path = root.join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write("settings.gradle", "rootProject.name = 'p'\n");
        write(
            "build.gradle",
            &format!(
                "plugins {{ id 'java' }}\n\
                 sourceSets {{ forked; inactive; executable }}\n\
                 tasks.withType(JavaCompile).configureEach {{\n\
                   javaCompiler.convention((org.gradle.jvm.toolchain.JavaCompiler) null)\n\
                 }}\n\
                 tasks.named('compileForkedJava') {{\n\
                   options.fork = true\n\
                   options.forkOptions.javaHome = file('{jdk}')\n\
                 }}\n\
                 tasks.named('compileInactiveJava') {{\n\
                   options.forkOptions.javaHome = file('{jdk}')\n\
                 }}\n\
                 tasks.named('compileExecutableJava') {{\n\
                   options.fork = true\n\
                   options.forkOptions.javaHome = file('{jdk}')\n\
                   options.forkOptions.executable = '{javac}'\n\
                 }}\n",
                jdk = fake_jdk.display(),
                javac = exec_jdk.join("bin/javac").display(),
            ),
        );
        write("src/main/java/p/A.java", "package p; class A {}\n");
        write("src/forked/java/p/F.java", "package p; class F {}\n");
        write("src/inactive/java/p/I.java", "package p; class I {}\n");
        write("src/executable/java/p/E.java", "package p; class E {}\n");

        let mut options = SyncOptions::new(root.clone());
        options.offline = true;
        let config = sync_gradle(&root, &options).unwrap();
        let module = &config.modules[0];

        let main = module
            .effective_compilations()
            .into_iter()
            .find(|c| c.name == "main")
            .unwrap();
        assert!(
            main.java_home
                .as_deref()
                .is_some_and(|home| Path::new(home).join("bin").is_dir()),
            "expected running JVM java_home fallback, got {:?}",
            main.java_home
        );

        let home_of = |name: &str| {
            module
                .effective_compilations()
                .into_iter()
                .find(|c| c.name == name)
                .unwrap()
                .java_home
        };
        assert_eq!(
            home_of("forked").as_deref(),
            Some(fake_jdk.to_string_lossy().as_ref()),
            "a forking task compiles with forkOptions.javaHome"
        );
        assert_eq!(
            home_of("inactive"),
            main.java_home,
            "fork settings without fork leave the running JVM compiling"
        );
        assert_eq!(
            home_of("executable").as_deref(),
            Some(exec_jdk.to_string_lossy().as_ref()),
            "a forking task's executable outranks its javaHome"
        );
    }
}
