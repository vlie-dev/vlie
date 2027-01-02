// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Compatibility retries for legacy Gradle builds.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use vlie_sync_core::environment::SyncEnvironment;
use vlie_sync_inputs::hashes::{BuildDiscoverySource, DiskBuildDiscoverySource};

use rustc_hash::FxHashSet;

use super::wrapper::GradleRelease;

/// Local Gradle distribution installed by mise or a wrapper.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledGradle {
    pub release: GradleRelease,
    pub patch: u32,
    pub binary: PathBuf,
}

/// Whether `stderr` indicates a buildscript `:classpath` failure on the retired
/// JCenter-only `org.jfrog.buildinfo:build-info-extractor:` artifact.
pub(super) fn needs_dead_jcenter_plugin_substitution(stderr: &str) -> bool {
    let mut buildscript = false;
    for line in stderr.lines() {
        if let Some((_, name)) = line.split_once("configuration '") {
            buildscript = name
                .split_once('\'')
                .is_some_and(|(path, _)| path == "classpath" || path.ends_with(":classpath"));
        }
        if buildscript && line.contains("Could not find org.jfrog.buildinfo:build-info-extractor:")
        {
            return true;
        }
    }
    false
}

/// Whether `stderr` reports a confirmed Gradle 9 removed-API plugin failure
/// (such as Shadow <= 8.1.1 setting removed `CopyProcessingSpec.fileMode` or
/// legacy plugins accessing removed `Convention` APIs).
pub(super) fn is_gradle_9_plugin_incompatibility(stderr: &str) -> bool {
    let copy_mode = stderr.contains("unknown property 'fileMode'")
        || stderr.contains("unknown property 'dirMode'");
    (copy_mode && (stderr.contains("CopySpec") || stderr.contains("ShadowApplicationPlugin")))
        || stderr.contains("CopyProcessingSpec.setFileMode")
        || stderr.contains("CopyProcessingSpec.setDirMode")
        || stderr.contains("CopyProcessingSpec.getFileMode")
        || stderr.contains("CopyProcessingSpec.getDirMode")
        || stderr.contains("org.gradle.api.plugins.Convention")
        || stderr.contains("org.gradle.api.internal.HasConvention")
}

fn gradle_user_home(home: Option<&Path>, environment: &SyncEnvironment) -> Option<PathBuf> {
    environment
        .var("GRADLE_USER_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| home.map(|home| home.join(".gradle")))
}

/// Gradle's completed toolchains can supply a daemon JVM even without mise.
/// Whether two binary paths refer to the same executable on disk.
pub(super) fn same_binary(a: &Path, b: &Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

fn gradle_binary_in(
    source: &dyn BuildDiscoverySource,
    install_dir: &Path,
) -> Option<(PathBuf, (GradleRelease, u32))> {
    #[cfg(windows)]
    const BIN_NAME: &str = "gradle.bat";
    #[cfg(not(windows))]
    const BIN_NAME: &str = "gradle";

    let direct = install_dir.join("bin").join(BIN_NAME);
    let version = install_dir
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(GradleRelease::parse_version);
    if source.is_file(&direct)
        && let Some(ver) = version
    {
        return Some((direct, ver));
    }
    let mut subdirs: Vec<PathBuf> = source
        .entries(install_dir)
        .into_iter()
        .filter(|p| source.is_directory(p))
        .collect();
    subdirs.sort();
    for sub in subdirs {
        let candidate = sub.join("bin").join(BIN_NAME);
        if source.is_file(&candidate)
            && let Some(ver) = sub
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(GradleRelease::parse_version)
                .or(version)
        {
            return Some((candidate, ver));
        }
    }
    None
}

/// Only completed wrapper distributions can supply a Gradle 8 retry.
pub(super) fn discover_gradle_installations(environment: &SyncEnvironment) -> Vec<InstalledGradle> {
    discover_gradle_installations_in(&DiskBuildDiscoverySource, environment)
}

/// Discover independent managed and wrapper caches from the sync environment.
pub fn discover_gradle_installations_in(
    source: &dyn BuildDiscoverySource,
    environment: &SyncEnvironment,
) -> Vec<InstalledGradle> {
    let home = environment.home();
    let mise = mise_data_dir_from(home.as_deref(), |name| {
        environment.var(name).map(OsString::from)
    });
    let gradle = gradle_user_home(home.as_deref(), environment);
    discover_gradle_installations_at(source, mise.as_deref(), gradle.as_deref())
}

/// `MISE_DATA_DIR`, else `mise` in `XDG_DATA_HOME`, in `LOCALAPPDATA` on
/// Windows, or in `~/.local/share`: the order `mise` itself looks in.
pub fn mise_data_dir_from(
    home: Option<&Path>,
    var: impl Fn(&str) -> Option<OsString>,
) -> Option<PathBuf> {
    let set = |name| {
        var(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    if let Some(dir) = set("MISE_DATA_DIR") {
        return Some(dir);
    }
    set("XDG_DATA_HOME")
        .or_else(|| set("LOCALAPPDATA").filter(|_| cfg!(windows)))
        .or_else(|| home.map(|home| home.join(".local/share")))
        .map(|dir| dir.join("mise"))
}

/// Discover complete Gradle distributions under explicit managed and wrapper-cache roots.
pub fn discover_gradle_installations_under(mise: &Path, gradle: &Path) -> Vec<InstalledGradle> {
    discover_gradle_installations_from(&DiskBuildDiscoverySource, mise, gradle)
}

/// Discover complete Gradle distributions using supplied filesystem observations.
pub fn discover_gradle_installations_from(
    source: &dyn BuildDiscoverySource,
    mise: &Path,
    gradle: &Path,
) -> Vec<InstalledGradle> {
    discover_gradle_installations_at(source, Some(mise), Some(gradle))
}

fn discover_gradle_installations_at(
    source: &dyn BuildDiscoverySource,
    mise: Option<&Path>,
    gradle: Option<&Path>,
) -> Vec<InstalledGradle> {
    let mise = mise
        .into_iter()
        .flat_map(|mise| source.entries(&mise.join("installs/gradle")));
    let wrappers = gradle
        .into_iter()
        .flat_map(|gradle| source.entries(&gradle.join("wrapper/dists")))
        .flat_map(|dist| {
            let name = dist.file_name().unwrap_or_default().to_string_lossy();
            let marker = format!("{name}.zip.ok");
            source
                .entries(&dist)
                .into_iter()
                .filter(move |hash| source.is_file(&hash.join(&marker)))
        });
    let mut seen = FxHashSet::default();
    let mut found = Vec::new();
    for dir in mise.chain(wrappers) {
        let Ok(canon) = source.canonicalize(&dir) else {
            continue;
        };
        if !source.is_directory(&canon) {
            continue;
        }
        let Some((bin, (release, patch))) = gradle_binary_in(source, &canon) else {
            continue;
        };
        let canon_bin = source.canonicalize(&bin).unwrap_or(bin);
        if seen.insert(canon_bin.clone()) {
            found.push(InstalledGradle {
                release,
                patch,
                binary: canon_bin,
            });
        }
    }
    found.sort_by(|a, b| (a.release, a.patch, &a.binary).cmp(&(b.release, b.patch, &b.binary)));
    found
}

/// Returns the newest installed Gradle 8 distribution, if any.
pub fn newest_gradle_8(installed: &[InstalledGradle]) -> Option<&InstalledGradle> {
    installed
        .iter()
        .filter(|g| g.release.major == 8)
        .max_by(|a, b| (a.release, a.patch, &a.binary).cmp(&(b.release, b.patch, &b.binary)))
}

/// Read the version from the distribution directory of the resolved
/// launcher, including one reached through an installation alias.
pub(super) fn installed_release(executable: &Path) -> Option<GradleRelease> {
    let executable = executable.canonicalize().ok()?;
    let dir = executable.parent()?.parent()?;
    GradleRelease::parse_version(dir.file_name()?.to_str()?).map(|(release, _)| release)
}
