// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The JDK a sync's build runs on, which builds the capture plugin and whose
//! javac the capture's wrapper runs.
//!
//! Maven and Gradle pick their JDK from `JAVA_HOME`, else the `java` on the
//! path, and never look at `javac`. A version manager puts a shim for `java` and `javac` on the path
//! that resolves to the manager's own executable, so the directory above a
//! shim's `bin` is no JDK. The JDK a shim stands for is the one the `java`
//! it starts in the project's directory reports as its `java.home`.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use super::options::{BuildTool, SyncError, SyncOptions};
use super::tool;
use vlie_sync_inputs::hashes::{BuildDiscoverySource, DiskBuildDiscoverySource};

/// The discovery steps that found no JDK, in the order they ran.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "{}; {}; {}",
    java_home_step(.java_home.as_deref()),
    java_step(.java),
    javac_step(.javac)
)]
pub struct JdkNotFound {
    /// `JAVA_HOME`'s value when it is set to a directory without a javac.
    java_home: Option<PathBuf>,
    /// What came of the `java` on the path.
    java: PathStep,
    /// What came of the `javac` on the path.
    javac: PathStep,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PathStep {
    /// No such command is on the path.
    Absent,
    /// The command resolves to this file, which leads to no JDK.
    NoJdk(PathBuf),
}

fn java_home_step(home: Option<&Path>) -> String {
    home.map_or_else(
        || "JAVA_HOME is not set".to_string(),
        |home| format!("JAVA_HOME ({}) has no bin/javac", home.display()),
    )
}

fn java_step(step: &PathStep) -> String {
    match step {
        PathStep::Absent => "no java is on the path".to_string(),
        PathStep::NoJdk(tool) => format!(
            "the java on the path (resolving to {}) reports no JDK with a javac",
            tool.display()
        ),
    }
}

fn javac_step(step: &PathStep) -> String {
    match step {
        PathStep::Absent => "no javac is on the path".to_string(),
        PathStep::NoJdk(tool) => format!(
            "the javac on the path resolves to {}, which is in no JDK",
            tool.display()
        ),
    }
}

/// What JDK discovery gives: the JDK or the steps that found none, unless
/// the sync itself has to end.
pub type Discovery = Result<Result<PathBuf, JdkNotFound>, SyncError>;

/// The JDK the `build_tool` build at `root` runs on, from the process's
/// environment.
///
/// # Errors
///
/// [`SyncError::Cancelled`] when the sync is canceled, and
/// [`SyncError::Timeout`] when the `java` on the path runs past the sync's
/// timeout.
pub fn find(root: &Path, build_tool: BuildTool, options: &SyncOptions) -> Discovery {
    let environment = options.sync_environment();
    find_in(
        root,
        environment.var("JAVA_HOME"),
        environment.var("PATH"),
        build_tool,
        options,
    )
}

/// The JDK a sync at `root` selects, given `java_home` and `path` as the
/// environment variables: the one `find_in` discovers for a build. `None`
/// when none is found or discovery ended early.
#[must_use]
pub fn selected_jdk_in(
    root: &Path,
    java_home: Option<&OsStr>,
    path: Option<&OsStr>,
) -> Option<PathBuf> {
    let options = SyncOptions::new(root.to_path_buf());
    find_in(root, java_home, path, BuildTool::Gradle, &options)
        .ok()?
        .ok()
}

/// The JDK for `java_home` and `path` as the environment variables: a
/// `JAVA_HOME` that holds a javac, else the JDK of the `java` on the path,
/// else the one the `javac` on the path sits in. The `java` is asked in
/// `root`, where a version manager's shim picks the project's version.
///
/// # Errors
///
/// As [`find`].
pub fn find_in(
    root: &Path,
    java_home: Option<&OsStr>,
    path: Option<&OsStr>,
    build_tool: BuildTool,
    options: &SyncOptions,
) -> Discovery {
    options.check_cancelled()?;
    let java_home = java_home.filter(|h| !h.is_empty()).map(PathBuf::from);
    if let Some(home) = java_home.as_ref().filter(|h| has_javac(h)) {
        return Ok(Ok(home.clone()));
    }
    let on_path = |name: &str| which::which_in(name, path, root).ok();
    let mut java = PathStep::Absent;
    if let Some(tool) = on_path("java") {
        let resolved = tool.canonicalize().unwrap_or_else(|_| tool.clone());
        if let Some(home) = jdk_above_bin(&resolved) {
            return Ok(Ok(home));
        }
        if let Some(home) = reported_jdk(root, &tool, path, build_tool, options)? {
            return Ok(Ok(home));
        }
        java = PathStep::NoJdk(resolved);
    }
    let mut javac = PathStep::Absent;
    if let Some(tool) = on_path("javac") {
        let resolved = tool.canonicalize().unwrap_or(tool);
        if let Some(home) = jdk_above_bin(&resolved) {
            return Ok(Ok(home));
        }
        javac = PathStep::NoJdk(resolved);
    }
    Ok(Err(JdkNotFound {
        java_home,
        java,
        javac,
    }))
}

/// The JVM available to the build tool's initial launcher.
pub enum LauncherJvm {
    /// The Java executable and its JVM home were found on disk.
    Found {
        /// JVM installation directory.
        home: PathBuf,
        /// Launcher executable.
        java: PathBuf,
    },
    /// A configured home has no usable Java executable.
    InvalidHome(PathBuf),
    /// The PATH launcher needs execution to identify its JVM.
    Unresolved(PathBuf),
    /// No Java executable was found on PATH.
    Missing,
}

/// Inspect the initial JVM for the selected build tool without starting Java.
pub fn inspect_launcher_jvm(root: &Path, system: vlie_project_model::BuildSystem) -> LauncherJvm {
    let home = match system {
        // Gradle constructs its initial Java home from a UTF-8 environment value.
        vlie_project_model::BuildSystem::Gradle => std::env::var("JAVA_HOME").ok().map(Into::into),
        _ => std::env::var_os("JAVA_HOME"),
    };
    inspect_launcher_jvm_in(root, home.as_deref(), std::env::var_os("PATH").as_deref())
}

/// Inspect the launcher's JVM with explicit JAVA_HOME and PATH inputs.
pub fn inspect_launcher_jvm_in(
    root: &Path,
    java_home: Option<&OsStr>,
    path: Option<&OsStr>,
) -> LauncherJvm {
    if let Some(home) = java_home.filter(|home| !home.is_empty()) {
        let home = root.join(home);
        let executable = if cfg!(windows) { "java.exe" } else { "java" };
        let java = home.join("bin").join(executable);
        return if tool::launcher_ready(&java) {
            LauncherJvm::Found { home, java }
        } else {
            LauncherJvm::InvalidHome(home)
        };
    }
    let Some(java) = which::which_in("java", path, root).ok() else {
        return LauncherJvm::Missing;
    };
    let resolved = java.canonicalize().unwrap_or_else(|_| java.clone());
    if let Some(bin) = resolved.parent().filter(|dir| dir.ends_with("bin"))
        && let Some(home) = bin.parent()
        && (vlie_runtime::jdk_feature_version(home).is_some()
            || home.ends_with("jre")
                && home
                    .parent()
                    .and_then(vlie_runtime::jdk_feature_version)
                    .is_some())
    {
        return LauncherJvm::Found {
            home: home.to_path_buf(),
            java,
        };
    }
    LauncherJvm::Unresolved(java)
}

/// Whether both paths name one directory, through any link.
pub fn same_directory(a: &Path, b: &Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

fn has_javac(home: &Path) -> bool {
    has_javac_from(&DiskBuildDiscoverySource, home)
}

fn has_javac_from(source: &dyn BuildDiscoverySource, home: &Path) -> bool {
    let bin = home.join("bin");
    source.is_file(&bin.join("javac")) || source.is_file(&bin.join("javac.exe"))
}

/// A compiler home with a readable feature version, or the enclosing JDK
/// when the supplied runtime is Java 8's nested `jre`.
pub fn versioned_jdk_home(home: &Path) -> Option<PathBuf> {
    versioned_jdk_home_from(&DiskBuildDiscoverySource, home)
}

/// Read the feature version from a regular JDK release file.
pub fn jdk_feature_version_from(source: &dyn BuildDiscoverySource, home: &Path) -> Option<u32> {
    let release = String::from_utf8(source.read_bytes(&home.join("release"))?).ok()?;
    vlie_core::parse_jdk_release_feature_version(&release)
}

/// Select a versioned compiler home using supplied filesystem observations.
pub fn versioned_jdk_home_from(source: &dyn BuildDiscoverySource, home: &Path) -> Option<PathBuf> {
    jdk_home_matching(home, |candidate| {
        has_javac_from(source, candidate) && jdk_feature_version_from(source, candidate).is_some()
    })
}

/// Resolve a home directly or through its enclosing Java 8 JDK.
fn jdk_home_matching(home: &Path, accepts: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let above_jre = home.parent().filter(|_| home.ends_with("jre"));
    [Some(home), above_jre]
        .into_iter()
        .flatten()
        .find(|candidate| accepts(candidate))
        .map(Path::to_path_buf)
}

/// The JDK whose `bin` holds `tool`: it holds a javac and a `release` file
/// naming its Java version. A shim directory named `bin` has no such file.
fn jdk_above_bin(tool: &Path) -> Option<PathBuf> {
    let bin = tool.parent().filter(|dir| dir.ends_with("bin"))?;
    versioned_jdk_home(bin.parent()?)
}

/// The `java.home` the `java` at `java` reports, or the directory above it
/// when that is JDK 8's nested `jre`, whichever holds a javac.
fn reported_jdk(
    root: &Path,
    java: &Path,
    path: Option<&OsStr>,
    build_tool: BuildTool,
    options: &SyncOptions,
) -> Result<Option<PathBuf>, SyncError> {
    let runner = tool::TimedProcessRunner::new(options);
    reported_jdk_with(root, java, path, build_tool, options, &runner)
}

/// Probes `java` for `java.home` through an injected [`vlie_core::ProcessRunner`]
/// port so callers and tests can substitute a fake without spawning a JVM.
///
/// # Errors
///
/// Returns [`SyncError::Timeout`] on [`std::io::ErrorKind::TimedOut`] and
/// [`SyncError::Cancelled`] on [`std::io::ErrorKind::Interrupted`].
pub fn reported_jdk_with(
    root: &Path,
    java: &Path,
    path: Option<&OsStr>,
    build_tool: BuildTool,
    options: &SyncOptions,
    runner: &dyn vlie_core::ProcessRunner,
) -> Result<Option<PathBuf>, SyncError> {
    let mut request = vlie_core::ProcessRequest::new(java)
        .arg("-XshowSettings:properties")
        .arg("-version")
        .current_dir(root);
    if let Some(path) = path {
        request = request.env("PATH", path);
    }
    let output = match runner.output(&request) {
        Ok(output) => output,
        Err(err) if err.kind() == std::io::ErrorKind::TimedOut => {
            return Err(SyncError::Timeout {
                tool: build_tool,
                after: options.timeout,
            });
        }
        Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {
            return Err(SyncError::Cancelled);
        }
        // A java that can't be started is a step that found nothing.
        Err(_) => return Ok(None),
    };
    let Some(home) = java_home_property(&String::from_utf8_lossy(&output.stderr)) else {
        return Ok(None);
    };
    let home = home.canonicalize().unwrap_or(home);
    Ok(jdk_home_matching(&home, has_javac))
}

/// The value of `java.home` in the settings `java -XshowSettings:properties`
/// prints, one `    name = value` line each.
fn java_home_property(settings: &str) -> Option<PathBuf> {
    settings.lines().find_map(|line| {
        let value = line.trim().strip_prefix("java.home =")?.trim();
        (!value.is_empty()).then(|| PathBuf::from(value))
    })
}
