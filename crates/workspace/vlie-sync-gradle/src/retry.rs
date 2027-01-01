// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Compatibility retries for legacy Gradle builds.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use vlie_sync_core::environment::SyncEnvironment;

use rustc_hash::FxHashSet;

use super::wrapper::GradleRelease;

/// Local Gradle distribution installed by mise or a wrapper.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct InstalledGradle {
    pub(super) release: GradleRelease,
    pub(super) patch: u32,
    pub(super) binary: PathBuf,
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

fn gradle_user_home(home: &Path, environment: &SyncEnvironment) -> PathBuf {
    environment
        .var("GRADLE_USER_HOME")
        .filter(|value| !value.is_empty())
        .map_or_else(|| home.join(".gradle"), PathBuf::from)
}

fn children(dir: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
}

/// Gradle's completed toolchains can supply a daemon JVM even without mise.
/// Whether two binary paths refer to the same executable on disk.
pub(super) fn same_binary(a: &Path, b: &Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

fn parse_gradle_version(name: &str) -> Option<(GradleRelease, u32)> {
    GradleRelease::parse_version(name.strip_prefix("gradle-").unwrap_or(name))
}

fn gradle_binary_in(install_dir: &Path) -> Option<(PathBuf, Option<(GradleRelease, u32)>)> {
    #[cfg(windows)]
    const BIN_NAME: &str = "gradle.bat";
    #[cfg(not(windows))]
    const BIN_NAME: &str = "gradle";

    let direct = install_dir.join("bin").join(BIN_NAME);
    if direct.is_file() {
        let ver = install_dir
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(parse_gradle_version);
        return Some((direct, ver));
    }
    let Ok(entries) = std::fs::read_dir(install_dir) else {
        return None;
    };
    let mut subdirs: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    subdirs.sort();
    for sub in subdirs {
        let candidate = sub.join("bin").join(BIN_NAME);
        if candidate.is_file() {
            let ver = sub
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(parse_gradle_version)
                .or_else(|| {
                    install_dir
                        .file_name()
                        .and_then(|n| n.to_str())
                        .and_then(parse_gradle_version)
                });
            return Some((candidate, ver));
        }
    }
    None
}

/// Only completed wrapper distributions can supply a Gradle 8 retry.
pub(super) fn discover_gradle_installations(environment: &SyncEnvironment) -> Vec<InstalledGradle> {
    environment
        .home()
        .and_then(|home| {
            let mise = mise_data_dir_from(Some(&home), |name| {
                environment.var(name).map(OsString::from)
            })?;
            Some(discover_gradle_installations_under(
                &mise,
                &gradle_user_home(&home, environment),
            ))
        })
        .unwrap_or_default()
}

/// `MISE_DATA_DIR`, else `mise` in `XDG_DATA_HOME`, in `LOCALAPPDATA` on
/// Windows, or in `~/.local/share`: the order `mise` itself looks in.
pub(super) fn mise_data_dir_from(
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

fn discover_gradle_installations_under(mise: &Path, gradle: &Path) -> Vec<InstalledGradle> {
    let mise = children(&mise.join("installs/gradle"));
    let wrappers = children(&gradle.join("wrapper/dists")).flat_map(|dist| {
        let name = dist.file_name().unwrap_or_default().to_string_lossy();
        let marker = format!("{name}.zip.ok");
        children(&dist).filter(move |hash| hash.join(&marker).is_file())
    });
    let mut seen = FxHashSet::default();
    let mut found = Vec::new();
    for dir in mise.chain(wrappers) {
        let Ok(canon) = dir.canonicalize() else {
            continue;
        };
        if !canon.is_dir() {
            continue;
        }
        let Some((bin, Some((release, patch)))) = gradle_binary_in(&canon) else {
            continue;
        };
        let canon_bin = bin.canonicalize().unwrap_or(bin);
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
pub(super) fn newest_gradle_8(installed: &[InstalledGradle]) -> Option<&InstalledGradle> {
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
    parse_gradle_version(dir.file_name()?.to_str()?).map(|(release, _)| release)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_gradle_versions_match_wrapper_distribution_versions() {
        for (name, expected) in [
            ("8.14.6", Some((GradleRelease::new(8, 14), 6))),
            ("gradle-9.1.0-rc-2", Some((GradleRelease::new(9, 1), 0))),
            ("gradle-6.0.invalid", None),
            ("gradle-6.0.1.2", None),
            ("gradle-4294967296.0", None),
        ] {
            assert_eq!(parse_gradle_version(name), expected, "{name}");
        }
    }

    #[test]
    fn discovers_only_completed_wrapper_distributions_and_chooses_newest_gradle_8() {
        let tmp = tempfile::TempDir::new().unwrap();
        let mise = tmp.path().join("mise");
        let gradle = tmp.path().join("gradle");
        let binary = if cfg!(windows) {
            "gradle.bat"
        } else {
            "gradle"
        };
        let install = |dir: &Path| {
            let bin = dir.join("bin").join(binary);
            std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
            std::fs::write(&bin, "").unwrap();
            bin
        };
        install(&mise.join("installs/gradle/8.6"));
        install(&mise.join("installs/gradle/9.1"));
        let completed = gradle.join("wrapper/dists/gradle-8.14.6-bin/hash");
        let expected = install(&completed.join("gradle-8.14.6"))
            .canonicalize()
            .unwrap();
        std::fs::write(completed.join("gradle-8.14.6-bin.zip.ok"), "").unwrap();
        let incomplete = gradle.join("wrapper/dists/gradle-8.15-bin/hash");
        install(&incomplete.join("gradle-8.15"));
        let found = discover_gradle_installations_under(&mise, &gradle);
        assert_eq!(found.len(), 3);
        assert_eq!(newest_gradle_8(&found).unwrap().binary, expected);
    }
}
