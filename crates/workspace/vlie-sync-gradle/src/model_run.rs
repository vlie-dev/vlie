// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Generation and model-task execution, retries and decoding.

use std::path::{Path, PathBuf};
use vlie_core::{ProcessOutput, ProcessRunner};

use super::generation::{self, GenerationOutcome, GenerationState, run_generation, save_outcome};
use super::invocation::{InitScript, build_warnings, invoke_gradle};
use super::jvm::{Jvms, fitting_java_home, supported_java_home, toolchain_paths_arg};
use super::report;
use super::retry;
use super::wrapper::{GradleRelease, gradle_release};
use vlie_sync_core::config::ProjectConfig;
use vlie_sync_core::model_file::ModelError;
use vlie_sync_core::options::{BuildTool, SyncError, SyncOptions};
use vlie_sync_core::raw_files::{clear_raw_files, remove_raw_files};
use vlie_sync_core::refinement::ExtractionScope;
use vlie_sync_core::{DownloadFailure, tool};

/// Inputs shared across the Gradle generation and model-extraction phases.
pub(super) struct ModelRunContext<'a> {
    pub(super) gradle: &'a Path,
    pub(super) script: &'a InitScript,
    pub(super) root: &'a Path,
    pub(super) output_path: &'a Path,
    pub(super) jvms: &'a Jvms,
    pub(super) options: &'a SyncOptions,
    pub(super) scope: ExtractionScope,
    pub(super) runner: &'a dyn ProcessRunner,
}

/// What the model run of a Gradle sync gave.
pub(super) struct ModelRun {
    /// The model as the init script wrote it.
    pub(super) raw: ProjectConfig,
    /// The first relevant lines Gradle reported, when it failed after
    /// writing the model.
    pub(super) failure: Option<String>,
    pub(super) downloads: Vec<DownloadFailure>,
    /// Source-generation failures or skipped native codegen plugins attributed
    /// during `vlieGenerate`.
    pub(super) generation_outcome: GenerationOutcome,
}

/// Run the build's source generators and then the model task, on a JVM the
/// build's Gradle runs on, and read the model it writes to `ctx.output_path`.
///
/// # Errors
///
/// What [`tool::run_request`] gives, a network failure (REQ-1140), or
/// [`SyncError::GradleFailed`] with the first relevant lines of its report
/// (REQ-1142), when Gradle wrote no model.
pub(super) fn run_model(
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
        runner,
    } = *ctx;
    let release = gradle_release(gradle);
    let mut args = script.model_args(release);

    if options.offline {
        args.push("--offline".into());
    }

    if options.verbose {
        args.push("--info".into());
    }

    if !super::jvm::has_toolchain_paths(root, options) {
        args.extend(toolchain_paths_arg(release, &jvms.installed));
    }

    // The JVM Gradle runs on must be one it can run on, which only a
    // failure says: a build whose settings plugins need a newer JVM than
    // `JAVA_HOME` (micronaut-core's needs 25), or a Gradle older than the
    // JVM, which can't read its class files (disruptor's Gradle 8.10 on 25).
    // Generation runs first, so its failure picks the JVM both runs use.
    // Generator warnings already reported, so a repeated run adds none.
    let mut gen_state = GenerationState::of(options);
    let generation = run_generation(
        gradle,
        &mut args,
        root,
        java_home_used,
        options,
        &mut gen_state,
        runner,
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
            runner,
        )?;
    }
    save_outcome(output_path, &gen_state.outcome)?;
    let mut output = invoke_gradle(gradle, &args, root, java_home_used, options, runner)?;
    if !output.success {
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
            clear_raw_files(output_path)?;
            gen_state.reset_for_retry(&args);
            run_generation(
                gradle,
                &mut args,
                root,
                java_home_used,
                options,
                &mut gen_state,
                runner,
            )?;
            save_outcome(output_path, &gen_state.outcome)?;
            output = invoke_gradle(gradle, &args, root, java_home_used, options, runner)?;
        }
    }

    if !output.success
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
            runner,
        )?;
        save_outcome(output_path, &gen_state.outcome)?;
        output = invoke_gradle(gradle, &args, root, java_home_used, options, runner)?;
    }

    // Retry an included build under its trusted enclosing build's dependency
    // verification policy when standalone verification could not load it.
    let mut verification_failure = None;
    if !output.success
        && !output_path.exists()
        && release.is_none_or(|r| r >= GradleRelease::DEPENDENCY_VERIFICATION)
        && String::from_utf8_lossy(&output.stderr).contains("Dependency verification failed")
        && let Some(outer) = gradle.parent()
        && let Ok(included) = root
            .canonicalize()
            .map(|p| vlie_project_model::trust::strip_verbatim_prefix(&p))
        && included != outer
        && included.starts_with(outer)
        && outer.join("gradle/verification-metadata.xml").is_file()
        && vlie_sync_core::ensure_workspace_trusted(outer, options, "Gradle").is_ok()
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
            runner,
        )?;
        save_outcome(output_path, &gen_state.outcome)?;
        match invoke_gradle(gradle, &args, outer, java_home_used, options, runner) {
            Ok(retry) => verification_failure = Some(std::mem::replace(&mut output, retry)),
            Err(error) if error.ends_sync() => return Err(error),
            _ => {}
        }
    }

    let mut preparation_failures =
        retry_classpath_preparation(ctx, &mut args, java_home_used, &mut output)?;
    // The enclosing retry may first require replanning a producer. Use its
    // output for that decision, then retain the original verification error
    // if the enclosing build still failed to produce a model.
    if !output.success
        && !output_path.exists()
        && let Some(original) = verification_failure
    {
        output = original;
    }
    let (raw, failure, downloads) = read_model_output(root, output_path, scope, &output, options)?;
    let failure = if preparation_failures.is_empty() {
        failure
    } else {
        preparation_failures.extend(failure);
        Some(preparation_failures.join("\n"))
    };
    Ok(ModelRun {
        raw,
        failure,
        downloads,
        generation_outcome: gen_state.outcome,
    })
}

/// Decode and validate the model from a Gradle invocation. A valid model
/// from a failed run retains the failure reason; invalid models are rejected.
pub(super) fn read_model_output(
    root: &Path,
    output_path: &Path,
    scope: ExtractionScope,
    output: &ProcessOutput,
    options: &SyncOptions,
) -> Result<(ProjectConfig, Option<String>, Vec<DownloadFailure>), SyncError> {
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
    report::sanitize_raw_model(output_path, options)?;
    let parsed = match std::fs::File::open(output_path) {
        Ok(file) => Some(vlie_sync_core::model_file::read_model_with_scope(
            std::io::BufReader::new(file),
            scope,
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(error.into()),
    };
    let raw = match parsed {
        Some(Ok(raw)) => raw,
        Some(Err(ModelError::Invalid(violation))) => {
            remove_raw_files(output_path);
            return Err(violation.into());
        }
        Some(Err(ModelError::Path(error))) => return Err(error.into()),
        Some(Err(ModelError::Json(error))) if error.is_io() => {
            return Err(SyncError::IoError(error.into()));
        }
        Some(Err(ModelError::Json(parse_error))) => {
            remove_raw_files(output_path);
            if output.success {
                return Err(SyncError::ParseError(parse_error.to_string()));
            }
            return Err(report::no_model(output, root, options));
        }
        None => {
            if output.success {
                return Err(SyncError::ParseError(
                    "Gradle did not produce sync output".into(),
                ));
            }
            return Err(report::no_model(output, root, options));
        }
    };
    let failure = (!output.success
        && !generation::is_only_user_compile_failure(output))
    .then(|| {
        // Visible, not silent: a model salvaged from a failed build may be
        // missing whatever the failing part would have contributed, and the
        // unresolved-reference rate in a corpus report is where that shows up.
        tracing::warn!(
            root = %root.display(),
            "Gradle exited with a failure but produced a model; using it, recorded as incomplete"
        );
        tool::error_lines(BuildTool::Gradle, output)
    });

    for warning in build_warnings(&String::from_utf8_lossy(&output.stderr)) {
        options.report_warn(&format!("Warning: {warning}"));
    }

    let downloads = report::downloads(output, root, options);
    Ok((raw, failure, downloads))
}

/// Replan after a named producer's dependency graph fails, keeping the
/// extracted model incomplete even if excluding that producer permits sync.
fn retry_classpath_preparation(
    ctx: &ModelRunContext<'_>,
    args: &mut Vec<PathBuf>,
    java_home: &str,
    output: &mut ProcessOutput,
) -> Result<Vec<String>, SyncError> {
    let mut preparation_failures = Vec::new();
    for _ in 0..generation::MAX_EXCLUDED_TASKS {
        if output.success || ctx.output_path.exists() {
            break;
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        let Some((task, cause)) = generation::unplannable_task(&stderr) else {
            break;
        };
        if args.iter().any(|arg| arg.as_os_str() == task) {
            break;
        }
        preparation_failures.push(format!(
            "classpath producer {task} could not be planned: {cause}"
        ));
        args.extend([PathBuf::from("--exclude-task"), PathBuf::from(task)]);
        let model_root = if args
            .iter()
            .any(|arg| arg.to_string_lossy().starts_with("-Dvlie.includedBuild="))
        {
            ctx.gradle.parent().unwrap_or(ctx.root)
        } else {
            ctx.root
        };
        *output = invoke_gradle(
            ctx.gradle,
            args,
            model_root,
            java_home,
            ctx.options,
            ctx.runner,
        )?;
    }
    Ok(preparation_failures)
}
