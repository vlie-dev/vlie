// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! JDK discovery and JVM selection on Gradle failure.

use std::path::{Path, PathBuf};

use rustc_hash::FxHashSet;
use vlie_sync_core::jdk::jdk_feature_version_from;
use vlie_sync_inputs::hashes::{BuildDiscoverySource, DiskBuildDiscoverySource};

use super::retry;
use super::wrapper::GradleRelease;
use vlie_sync_core::options::SyncOptions;

/// The JVMs a Gradle sync can run Gradle on.
pub struct Jvms {
    /// The home Gradle runs on unless a failure says to change it, the
    /// environment's `JAVA_HOME`.
    pub default: String,
    /// Every installed JDK home, as [`discover_java_installations`] finds them.
    pub installed: Vec<PathBuf>,
}

use vlie_sync_core::environment::SyncEnvironment;

impl Jvms {
    /// The JVMs of the host the sync runs on.
    pub fn of_host(environment: &SyncEnvironment) -> Self {
        Self {
            default: environment
                .var("JAVA_HOME")
                .and_then(|home| home.to_str())
                .unwrap_or_default()
                .to_owned(),
            installed: discover_java_installations(environment),
        }
    }
}

/// Whether the build already names its Gradle toolchain installation paths.
/// Do not replace these with host discovery, which could select a different
/// compiler even when the build disables auto-detection.
pub(super) fn has_toolchain_paths(root: &Path, options: &SyncOptions) -> bool {
    use vlie_sync_core::{network, options::BuildTool};

    const PROPERTY: &str = "org.gradle.java.installations.paths";
    if options.settings.gradle.properties.contains_key(PROPERTY) {
        return true;
    }
    let environment = options.sync_environment();
    network::settings_layers(BuildTool::Gradle, environment, root)
        .iter()
        .flat_map(|path| network::properties(path))
        .any(|(key, _)| key == PROPERTY || key.strip_prefix("systemProp.") == Some(PROPERTY))
        || network::options(BuildTool::Gradle, environment, root)
            .iter()
            .flat_map(|(_, args)| args)
            .any(|arg| {
                arg.strip_prefix("-D")
                    .and_then(|arg| arg.split_once('='))
                    .is_some_and(|(key, _)| key == PROPERTY)
            })
}

/// Advertises every installed JDK to Gradle's toolchain resolution, so a
/// build asking for another Java version than `JAVA_HOME`'s gets one that is
/// already installed rather than a download, which fails without a configured
/// repository. The paths only add candidates to Gradle's own detection.
///
/// A release from `GradleRelease::TOOLCHAIN_PATHS_AS_SYSTEM_PROPERTY` takes
/// them as a system property: it deprecates the project property, which fails
/// a build running with `org.gradle.warning.mode=fail`. Older releases, and
/// one of unknown version, read the project property only.
pub fn toolchain_paths_arg(
    release: Option<GradleRelease>,
    installed: &[PathBuf],
) -> Option<PathBuf> {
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

/// The installed JDK a Gradle failure says to run on instead: the smallest
/// at least the version a build requires, or — when Gradle can't read the
/// current JVM's class files — the newest installed JDK inside the wrapper
/// release's supported range when known (REQ-0996), else the newest below the
/// unreadable JVM. `None` when the failure says neither.
pub(super) fn fitting_java_home(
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
pub(super) fn supported_java_home(
    release: GradleRelease,
    java_home: &str,
    installed: &[PathBuf],
    options: &SyncOptions,
) -> Option<PathBuf> {
    let running = release.running_java();
    let used = jdk_feature_version_from(&DiskBuildDiscoverySource, Path::new(java_home))?;
    if running.contains(&used) {
        return None;
    }
    let (_, home) = installed
        .iter()
        .filter_map(|path| {
            jdk_feature_version_from(&DiskBuildDiscoverySource, path).map(|v| (v, path))
        })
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
pub fn unsupported_class_major(stderr: &str) -> Option<u32> {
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
pub fn java_home_below(installed: &[PathBuf], major: u32) -> Option<PathBuf> {
    java_home_below_from(&DiskBuildDiscoverySource, installed, major)
}

/// Choose the highest observed JDK feature below the bound.
pub fn java_home_below_from(
    source: &dyn BuildDiscoverySource,
    installed: &[PathBuf],
    major: u32,
) -> Option<PathBuf> {
    installed
        .iter()
        .filter_map(|path| jdk_feature_version_from(source, path).map(|v| (v, path.clone())))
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
pub fn required_jvm_major(stderr: &str) -> Option<u32> {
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
pub fn java_home_at_least(installed: &[PathBuf], major: u32) -> Option<PathBuf> {
    java_home_at_least_from(&DiskBuildDiscoverySource, installed, major)
}

/// Choose the lowest observed JDK feature satisfying the bound.
pub fn java_home_at_least_from(
    source: &dyn BuildDiscoverySource,
    installed: &[PathBuf],
    major: u32,
) -> Option<PathBuf> {
    let mut candidates: Vec<(u32, PathBuf)> = installed
        .iter()
        .filter_map(|path| jdk_feature_version_from(source, path).map(|v| (v, path.clone())))
        .filter(|(v, _)| *v >= major)
        .collect();
    candidates.sort();
    candidates.into_iter().next().map(|(_, path)| path)
}

/// Every distinct local JDK home available to Gradle's retry and toolchains.
pub fn discover_java_installations(environment: &SyncEnvironment) -> Vec<PathBuf> {
    use vlie_runtime::jdk;

    let roots = java_installation_roots(environment);
    let explicit = environment
        .var("JAVA_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    let on_path = environment.var("PATH").and_then(jdk::java_home_on_path);
    discover_java_installations_under(&roots, explicit.into_iter().chain(on_path))
}

/// JDK search roots derived solely from the sync environment and system layout.
pub fn java_installation_roots(environment: &SyncEnvironment) -> Vec<PathBuf> {
    use vlie_runtime::jdk;
    let program_files = jdk::distinct_dirs(
        ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"]
            .into_iter()
            .filter_map(|name| environment.var(name).map(std::ffi::OsString::from)),
    );
    let mut roots = jdk::system_install_roots(&jdk::unix_install_roots(), &program_files);
    roots.extend(managed_java_roots(environment.home().as_deref(), |name| {
        environment.var(name).map(std::ffi::OsString::from)
    }));
    roots
}

/// Installation directories owned by mise and SDKMAN.
pub fn managed_java_roots(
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
pub fn discover_java_installations_under(
    roots: &[PathBuf],
    homes: impl IntoIterator<Item = PathBuf>,
) -> Vec<PathBuf> {
    discover_java_installations_from(&DiskBuildDiscoverySource, roots, homes)
}

/// Discover canonical, versioned JDK homes from filesystem observations.
pub fn discover_java_installations_from(
    source: &dyn BuildDiscoverySource,
    roots: &[PathBuf],
    homes: impl IntoIterator<Item = PathBuf>,
) -> Vec<PathBuf> {
    let entries = roots.iter().flat_map(|root| {
        if let Some(home) = java_installation_at(source, root) {
            return vec![home];
        }
        source
            .entries(root)
            .into_iter()
            .filter_map(|entry| java_installation_at(source, &entry))
            .collect()
    });
    let mut seen = FxHashSet::default();
    let mut paths: Vec<_> = homes
        .into_iter()
        .filter_map(|home| java_installation_at(source, &home))
        .chain(entries)
        .filter_map(|home| source.canonicalize(&home).ok())
        // Gradle's start script cannot use a home with a verbatim prefix.
        .map(|home| vlie_project_model::trust::strip_verbatim_prefix(&home))
        .filter(|home| seen.insert(home.clone()))
        .collect();
    paths.sort_by_cached_key(|home| (jdk_feature_version_from(source, home), home.clone()));
    paths
}

/// A JDK installation can be a plain home or a macOS bundle. Resolve
/// Java 8's nested JRE to its compiler home and reject launcher-only homes.
fn java_installation_at(source: &dyn BuildDiscoverySource, entry: &Path) -> Option<PathBuf> {
    vlie_runtime::jdk::home_candidates(entry)
        .iter()
        .filter_map(|home| vlie_sync_core::jdk::versioned_jdk_home_from(source, home))
        .find(|home| {
            source.is_file(&home.join("bin/java")) || source.is_file(&home.join("bin/java.exe"))
        })
}
