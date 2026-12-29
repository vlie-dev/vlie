// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Raw-model recovery, buildSrc merging and model normalization.

use std::path::{Path, PathBuf};

use vlie_common::jdk_feature_version;

use super::super::Extracted;
use super::super::config::{FailedBuild, ProjectConfig};
use super::super::model_file::ModelError;
use super::super::options::{SyncError, SyncOptions};
use super::super::refinement::ExtractionScope;
use super::SYNC_OUTPUT;
use super::generation::{self, GenerationOutcome, apply_generation_outcome, load_outcome};
use super::invocation::{InitScript, invoke_gradle};
use super::jvm::Jvms;
use super::model_run::{ModelRunContext, read_model_output, run_model};
use super::wrapper::gradle_release;

/// Why a model recovered from an interrupted sync is incomplete, as its
/// root build's entry in [`ProjectConfig::failed_builds`] says.
const INTERRUPTED: &str = "an earlier sync was interrupted after Gradle wrote this model; \
     re-run `vlie sync --resync` to rebuild it";

pub(super) fn extract_model(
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
    let (mut raw, failure, generation_outcome) =
        match recover_interrupted(&output_path, options, scope)? {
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
/// fails decoding or validation, or has a malformed generation sidecar.
/// Both files are removed so the run that follows reads its own output.
pub(super) fn recover_interrupted(
    output_path: &Path,
    options: &SyncOptions,
    scope: ExtractionScope,
) -> Result<Option<(ProjectConfig, GenerationOutcome)>, SyncError> {
    let remove = || generation::clear_raw_files(output_path);
    if options.resync {
        remove()?;
        return Ok(None);
    }
    let file = match std::fs::File::open(output_path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    match super::super::model_file::read_model_with_scope(std::io::BufReader::new(file), scope) {
        Ok(recovered) => match load_outcome(output_path) {
            Ok(outcome) => Ok(Some((recovered, outcome))),
            Err(SyncError::ParseError(_)) => {
                remove()?;
                Ok(None)
            }
            Err(error) => Err(error),
        },
        Err(ModelError::Json(error)) if error.is_io() => Err(SyncError::IoError(error.into())),
        Err(ModelError::Path(error)) => Err(error.into()),
        Err(ModelError::Json(_) | ModelError::Invalid(_)) => {
            remove()?;
            Ok(None)
        }
    }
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
/// unusual layout) retains the outer modules and records the model as
/// incomplete.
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
    if super::super::ensure_workspace_trusted(&buildsrc_dir, options, "Gradle").is_err() {
        return Ok(());
    }
    let _buildsrc_lock = super::super::run::acquire_sync_lock(&buildsrc_dir)?;

    let mut args = script.model_args(gradle_release(gradle));
    if options.offline {
        args.push("--offline".into());
    }
    // Only this run's output is read, so whatever an earlier run left is
    // removed first.
    let output_path = buildsrc_dir.join(SYNC_OUTPUT);
    let result: Result<ProjectConfig, SyncError> = (|| {
        generation::clear_raw_files(&output_path)?;
        let output = invoke_gradle(gradle, &args, &buildsrc_dir, java_home, options)?;
        let (mut model, failure) = read_model_output(
            &buildsrc_dir,
            &output_path,
            ExtractionScope::Nested,
            &output,
            options,
        )?;
        if let Some(error) = failure {
            record_root_failure(&mut model, error);
        }
        Ok(model)
    })();
    generation::remove_raw_files(&output_path);
    match result {
        Ok(buildsrc_raw) => {
            for warning in merge_buildsrc_model(root, raw, buildsrc_raw) {
                options.report_warn(&warning);
            }
        }
        Err(error) if error.ends_sync() => return Err(error),
        Err(error) => super::super::nested::record_nested_failure(raw, "buildSrc", &error, options),
    }
    Ok(())
}

/// Splices `buildsrc_raw` — a `ProjectConfig` synced with `buildSrc` itself
/// as the invocation root — into `raw`, remapping every id and path so the
/// merged model reads as if `buildSrc` were an ordinary subproject of the
/// build being synced. Pulled out of [`sync_and_merge_buildsrc`] as a pure
/// function so the remapping itself — the part with real logic to get
/// wrong — is unit-testable without invoking Gradle.
pub(super) fn merge_buildsrc_model(
    root: &Path,
    raw: &mut ProjectConfig,
    buildsrc_raw: ProjectConfig,
) -> Vec<String> {
    super::super::nested::merge_build(root, raw, buildsrc_raw, "buildSrc")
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
pub(super) fn drop_kotlin_dsl_roots(config: &mut ProjectConfig) {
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
pub(super) fn drop_javac_operands(config: &mut ProjectConfig) {
    for module in &mut config.modules {
        if let Some(compiler) = &mut module.compiler
            && !compiler.java_compiler_command_line
        {
            let args = std::mem::take(&mut compiler.java_compiler_args);
            compiler.java_compiler_args = super::super::maven::drop_operands(args);
        }
        for compilation in &mut module.compilations {
            if compilation.java_compiler_command_line {
                continue;
            }
            if let Some(args) = compilation.java_compiler_args.take() {
                compilation.java_compiler_args = Some(super::super::maven::drop_operands(args));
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
pub(super) fn pin_legacy_source_platform(
    config: &mut ProjectConfig,
    gradle_jvm: &str,
    installed: &[PathBuf],
) {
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
