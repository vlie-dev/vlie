// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The bundled init script, process lifetime, command arguments and reports.

use rustc_hash::FxHashSet;
use std::path::{Path, PathBuf};
use vlie_core::{ProcessOutput, ProcessRequest, ProcessRunner};

use super::wrapper::GradleRelease;
use vlie_sync_core::capture::CaptureKit;
use vlie_sync_core::options::{BuildTool, SyncError, SyncOptions};
use vlie_sync_core::tool;

/// The options every model run passes Gradle `release`, a release the
/// wrapper doesn't name being taken as a current one.
pub fn model_task_options(release: Option<GradleRelease>) -> Vec<PathBuf> {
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

/// What follows `prefix` on the lines of `stderr` that start with it, each
/// once, in order.
pub fn prefixed_lines<'a>(stderr: &'a str, prefix: &str) -> Vec<&'a str> {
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
pub fn missing_protoc_plugins(stderr: &str) -> Vec<&str> {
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
pub fn build_warnings(stderr: &str) -> Vec<&str> {
    prefixed_lines(stderr, "vlie-warning: ")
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

    pub(super) fn registry(&self) -> PathBuf {
        self.dir.join("daemon")
    }

    pub(super) fn registry_option(&self) -> PathBuf {
        let mut option = std::ffi::OsString::from("-Dorg.gradle.daemon.registry.base=");
        option.push(self.registry());
        option.into()
    }

    pub fn model_args(&self, release: Option<GradleRelease>) -> Vec<PathBuf> {
        let mut args = vec![
            "--init-script".into(),
            self.path().to_path_buf(),
            "vliePrepareClasspath".into(),
            "vlieProjectModel".into(),
            "--continue".into(),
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
///
/// # Errors
/// Returns a sync error if the script directory or file cannot be created.
pub fn bundled_gradle_init_script() -> Result<InitScript, SyncError> {
    let init_script = include_str!("vlie-gradle-init.gradle");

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
        &vlie_sync_core::config::PROJECT_CONFIG_VERSION.to_string(),
    );
    std::fs::write(&script.path, init_script)?;
    Ok(script)
}

/// Run Gradle once with an explicit `JAVA_HOME`, for at most the sync's
/// timeout.
///
/// # Errors
///
/// What [`tool::run_request`] gives.
pub fn invoke_gradle(
    gradle: &Path,
    args: &[PathBuf],
    root: &Path,
    java_home: &str,
    options: &SyncOptions,
    runner: &dyn ProcessRunner,
) -> Result<ProcessOutput, SyncError> {
    let mut request = ProcessRequest::new(gradle).current_dir(root);
    request
        .args
        .extend(args.iter().map(|arg| arg.as_os_str().to_owned()));
    for (name, value) in &options.settings.gradle.properties {
        request = request.arg(format!("-P{name}={value}"));
    }
    for script in &options.settings.gradle.init_scripts {
        request = request
            .arg("--init-script")
            .arg(options.init_script_path(script));
    }
    request = if java_home.is_empty() {
        request.env_remove("JAVA_HOME")
    } else {
        request.env("JAVA_HOME", java_home)
    };
    // Only the run that compiles captures; the init script reads the
    // environment (ADR-0592).
    let kit = options
        .capture
        .as_ref()
        .filter(|_| args.iter().any(|a| a.as_os_str() == "vlieGenerate"));
    request = CaptureKit::apply_or_clear_request(kit, request);
    if let Some(home) =
        vlie_sync_core::process::fallback_gradle_user_home(options.sync_environment())
    {
        request = request.env("GRADLE_USER_HOME", home);
    }
    if options.verbose {
        options.report_info(&format!(
            "Invoking Gradle: {} {:?}",
            gradle.display(),
            loggable_args(&request, options)
        ));
    }
    let run = || tool::run_request(runner, &request, BuildTool::Gradle, options);
    match kit {
        Some(kit) => kit.answering(options, run),
        None => run(),
    }
}

/// The arguments of `cmd` with the values of the build properties of
/// `.vlie.toml` left out, which may be secrets.
fn loggable_args(request: &ProcessRequest, options: &SyncOptions) -> Vec<String> {
    let properties = &options.settings.gradle.properties;
    request
        .args
        .iter()
        .map(|arg| {
            let arg = arg.to_string_lossy();
            let named = arg.strip_prefix("-P").and_then(|p| p.split_once('='));
            match named {
                Some((name, _)) if properties.iter().any(|(own, _)| own == name) => {
                    format!("-P{name}={}", vlie_sync_core::redact::HIDDEN)
                }
                _ => arg.into_owned(),
            }
        })
        .collect()
}
