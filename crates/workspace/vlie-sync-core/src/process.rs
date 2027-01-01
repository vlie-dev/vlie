// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Running a build tool's process, which a cancelled sync stops
//! (REQ-9826).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::environment::SyncEnvironment;
use super::network;
use super::options::BuildTool;

/// A writable fallback `GRADLE_USER_HOME` when the caller did not set
/// `GRADLE_USER_HOME` and Gradle's default `~/.gradle` (or an existing
/// `native` or `caches` subdirectory inside it) cannot be written by this
/// process.
pub fn fallback_gradle_user_home(environment: &SyncEnvironment) -> Option<PathBuf> {
    let var = |name| environment.var(name).map(OsString::from);
    fallback_gradle_user_home_with(var("GRADLE_USER_HOME"), environment.home(), || {
        writable_fallback_dir(Path::new("gradle"))
    })
}

/// Choose a Gradle home using a supplied fallback directory provider.
pub fn fallback_gradle_user_home_with(
    env_gradle_user_home: Option<OsString>,
    home_dir: Option<PathBuf>,
    fallback: impl FnOnce() -> Option<PathBuf>,
) -> Option<PathBuf> {
    if env_gradle_user_home.is_some_and(|value| !value.is_empty()) {
        return None;
    }
    let usable = home_dir.is_some_and(|home| {
        let gradle = home.join(".gradle");
        dir_is_writable(&gradle)
            && ["native", "caches"]
                .into_iter()
                .all(|sub| optional_subdir_is_writable(&gradle.join(sub)))
    });
    if usable { None } else { fallback() }
}

/// A writable fallback `-Dmaven.repo.local` directory when neither
/// option of the build at `root` sets `maven.repo.local` and Maven's
/// effective local repository (`<localRepository>` in the settings files
/// that apply, else `~/.m2/repository`, together with any existing `.locks`
/// directory) cannot be written by this process.
pub fn fallback_maven_local_repo(environment: &SyncEnvironment, root: &Path) -> Option<PathBuf> {
    fallback_maven_local_repo_in(environment, root, || {
        writable_fallback_dir(&Path::new("m2").join("repository"))
    })
}

/// Choose a Maven repository with a supplied fallback directory provider.
pub fn fallback_maven_local_repo_in(
    environment: &SyncEnvironment,
    root: &Path,
    fallback: impl FnOnce() -> Option<PathBuf>,
) -> Option<PathBuf> {
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let sets_repository = network::options(BuildTool::Maven, environment, &root)
        .iter()
        .flat_map(|(_, arguments)| arguments)
        .any(|argument| {
            let property = argument.trim_start_matches(['"', '\'']);
            let property = property
                .strip_prefix("-D")
                .or_else(|| property.strip_prefix("--define="))
                .unwrap_or(property);
            property.split('=').next() == Some("maven.repo.local")
        });
    fallback_maven_local_repo_with(
        sets_repository,
        &network::settings_layers(BuildTool::Maven, environment, &root),
        environment.home().as_deref(),
        &root,
        fallback,
    )
}

/// Choose a Maven repository using explicit settings and a fallback provider.
pub fn fallback_maven_local_repo_with(
    sets_repository: bool,
    settings: &[PathBuf],
    home_dir: Option<&Path>,
    root: &Path,
    fallback: impl FnOnce() -> Option<PathBuf>,
) -> Option<PathBuf> {
    if sets_repository {
        return None;
    }
    let repo = match configured_maven_local_repo(settings, home_dir, root) {
        ConfiguredRepo::Dynamic => return None,
        ConfiguredRepo::Path(path) => path,
        ConfiguredRepo::Unknown => return fallback(),
    };
    let usable = dir_is_writable(&repo) && optional_subdir_is_writable(&repo.join(".locks"));
    if usable { None } else { fallback() }
}

enum ConfiguredRepo {
    Path(PathBuf),
    Dynamic,
    Unknown,
}

/// The local repository the first of the `settings` files that names one
/// configures, else `~/.m2/repository`. Unresolved `${...}` placeholders other
/// than `${user.home}` leave repository selection to Maven.
fn configured_maven_local_repo(
    settings: &[PathBuf],
    home: Option<&Path>,
    root: &Path,
) -> ConfiguredRepo {
    for path in settings {
        if path.to_string_lossy().contains("${") {
            return ConfiguredRepo::Dynamic;
        }
        let named = vlie_sync_inputs::hashes::read_text(path).and_then(|xml| {
            vlie_sync_inputs::hashes::parse_xml(&xml)?
                .root_element()
                .children()
                .find(|node| node.has_tag_name("localRepository"))
                .and_then(vlie_sync_inputs::hashes::element_text)
        });
        let Some(raw) = named else { continue };
        let expanded = match home {
            Some(home) => raw.replace("${user.home}", &home.to_string_lossy()),
            None => raw,
        };
        if expanded.contains("${") {
            return ConfiguredRepo::Dynamic;
        }
        return ConfiguredRepo::Path(root.join(expanded));
    }
    home.map_or(ConfiguredRepo::Unknown, |home| {
        ConfiguredRepo::Path(home.join(".m2/repository"))
    })
}

/// A writable directory under Vlie's user cache, falling back to the system
/// temporary directory when the user cache itself cannot be written.
fn writable_fallback_dir(subpath: &Path) -> Option<PathBuf> {
    let candidates = [
        vlie_core::user_cache_dir().join(subpath),
        std::env::temp_dir().join("vlie").join(subpath),
    ];
    candidates
        .into_iter()
        .find(|candidate| std::fs::create_dir_all(candidate).is_ok() && dir_is_writable(candidate))
}

/// Whether `path` either does not exist yet or is a writable directory.
fn optional_subdir_is_writable(path: &Path) -> bool {
    match std::fs::symlink_metadata(path) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => true,
        Ok(_) => dir_is_writable(path),
        Err(_) => false,
    }
}

/// Whether this process can create files inside `dir` (or inside its nearest
/// existing ancestor when `dir` does not yet exist).
/// Whether the directory can hold new files.
pub fn dir_is_writable(dir: &Path) -> bool {
    let target = match std::fs::symlink_metadata(dir) {
        Ok(_) => {
            if !dir.is_dir() {
                return false;
            }
            dir
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            let mut ancestor = dir.parent();
            loop {
                let Some(candidate) = ancestor else {
                    return false;
                };
                match std::fs::symlink_metadata(candidate) {
                    Ok(_) => {
                        if !candidate.is_dir() {
                            return false;
                        }
                        break candidate;
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        ancestor = candidate.parent();
                    }
                    Err(_) => return false,
                }
            }
        }
        Err(_) => return false,
    };
    static PROBE: AtomicU64 = AtomicU64::new(0);
    let probe = target.join(format!(
        ".vlie-write-probe-{}-{}",
        std::process::id(),
        PROBE.fetch_add(1, Ordering::Relaxed)
    ));
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

