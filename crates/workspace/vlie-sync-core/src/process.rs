// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Running a build tool's process, which a cancelled sync stops
//! (REQ-9826).

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use vlie_sync_inputs::hashes::{BuildDiscoverySource, DiskBuildDiscoverySource};

use super::environment::SyncEnvironment;
use super::network;
use super::options::BuildTool;

/// Filesystem operations used to choose writable build-tool caches.
pub trait CacheDirectorySource {
    /// File observations for choosing a build-tool cache.
    fn files(&self) -> &dyn BuildDiscoverySource;
    /// Whether the entry exists, without following its final link. This
    /// distinguishes a missing subdirectory from a broken link or denied read.
    ///
    /// # Errors
    /// Returns an I/O error if entry metadata is inaccessible.
    fn entry(&self, path: &Path) -> io::Result<()>;
    /// Attempt to create and remove a probe inside an existing directory.
    fn probe(&self, path: &Path) -> bool;
    /// Create a fallback directory, including absent parent directories.
    fn create_directory(&self, path: &Path) -> bool;
    /// The user-cache and temporary fallback roots, in order.
    fn fallback_roots(&self) -> [PathBuf; 2];
}

/// The local filesystem operations used by build-tool cache selection.
pub struct DiskCacheDirectorySource;

impl CacheDirectorySource for DiskCacheDirectorySource {
    fn files(&self) -> &dyn BuildDiscoverySource {
        &DiskBuildDiscoverySource
    }

    fn entry(&self, path: &Path) -> io::Result<()> {
        self.files().entry_no_follow(path)
    }

    fn probe(&self, path: &Path) -> bool {
        static PROBE: AtomicU64 = AtomicU64::new(0);
        let probe = path.join(format!(
            ".vlie-write-probe-{}-{}",
            std::process::id(),
            PROBE.fetch_add(1, Ordering::Relaxed)
        ));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&probe)
        {
            Ok(file) => {
                drop(file);
                let _ = std::fs::remove_file(&probe);
                true
            }
            Err(_) => false,
        }
    }

    fn create_directory(&self, path: &Path) -> bool {
        std::fs::create_dir_all(path).is_ok()
    }

    fn fallback_roots(&self) -> [PathBuf; 2] {
        [
            vlie_core::user_cache_dir(),
            std::env::temp_dir().join("vlie"),
        ]
    }
}

/// A writable fallback `GRADLE_USER_HOME` when the caller did not set
/// `GRADLE_USER_HOME` and Gradle's default `~/.gradle` (or an existing
/// `native` or `caches` subdirectory inside it) cannot be written by this
/// process.
pub fn fallback_gradle_user_home(environment: &SyncEnvironment) -> Option<PathBuf> {
    fallback_gradle_user_home_from(&DiskCacheDirectorySource, environment)
}

/// Choose a Gradle home from the supplied cache directory observations.
pub fn fallback_gradle_user_home_from(
    source: &dyn CacheDirectorySource,
    environment: &SyncEnvironment,
) -> Option<PathBuf> {
    if environment
        .var("GRADLE_USER_HOME")
        .is_some_and(|value| !value.is_empty())
    {
        return None;
    }
    let usable = environment.home().is_some_and(|home| {
        let gradle = home.join(".gradle");
        dir_is_writable_from(source, &gradle)
            && ["native", "caches"]
                .into_iter()
                .all(|sub| optional_subdir_is_writable(source, &gradle.join(sub)))
    });
    if usable {
        None
    } else {
        writable_fallback_dir(source, Path::new("gradle"))
    }
}

/// A writable fallback `-Dmaven.repo.local` directory when neither
/// option of the build at `root` sets `maven.repo.local` and Maven's
/// effective local repository (`<localRepository>` in the settings files
/// that apply, else `~/.m2/repository`, together with any existing `.locks`
/// directory) cannot be written by this process.
pub fn fallback_maven_local_repo(environment: &SyncEnvironment, root: &Path) -> Option<PathBuf> {
    fallback_maven_local_repo_from(&DiskCacheDirectorySource, environment, root)
}

/// Choose a Maven repository from the supplied cache directory observations.
pub fn fallback_maven_local_repo_from(
    source: &dyn CacheDirectorySource,
    environment: &SyncEnvironment,
    root: &Path,
) -> Option<PathBuf> {
    let files = source.files();
    let root = files
        .canonicalize(root)
        .unwrap_or_else(|_| root.to_path_buf());
    let options = network::options_from(files, BuildTool::Maven, environment, &root);
    if options
        .iter()
        .any(|(_, arguments)| defines_local_repository(arguments))
    {
        return None;
    }
    let fallback = || writable_fallback_dir(source, &Path::new("m2").join("repository"));
    let settings = network::settings_layers_from(files, BuildTool::Maven, environment, &root);
    let repo =
        match configured_maven_local_repo(files, &settings, environment.home().as_deref(), &root) {
            ConfiguredRepo::Dynamic => return None,
            ConfiguredRepo::Path(path) => path,
            ConfiguredRepo::Unknown => return fallback(),
        };
    let usable = dir_is_writable_from(source, &repo)
        && optional_subdir_is_writable(source, &repo.join(".locks"));
    if usable { None } else { fallback() }
}

fn defines_local_repository(arguments: &[String]) -> bool {
    let mut arguments = arguments.iter().map(String::as_str);
    while let Some(argument) = arguments.next() {
        let property = match argument {
            "-D" | "--define" => arguments.next(),
            argument => argument
                .strip_prefix("-D")
                .or_else(|| argument.strip_prefix("--define=")),
        };
        if property.is_some_and(|property| property.split('=').next() == Some("maven.repo.local")) {
            return true;
        }
    }
    false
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
    source: &dyn BuildDiscoverySource,
    settings: &[PathBuf],
    home: Option<&Path>,
    root: &Path,
) -> ConfiguredRepo {
    for path in settings {
        if path.to_string_lossy().contains("${") {
            return ConfiguredRepo::Dynamic;
        }
        let named = source.read_text(path).and_then(|xml| {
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
fn writable_fallback_dir(source: &dyn CacheDirectorySource, subpath: &Path) -> Option<PathBuf> {
    source
        .fallback_roots()
        .into_iter()
        .map(|root| root.join(subpath))
        .find(|candidate| source.create_directory(candidate) && source.probe(candidate))
}

/// Whether `path` either does not exist yet or is a writable directory.
fn optional_subdir_is_writable(source: &dyn CacheDirectorySource, path: &Path) -> bool {
    match source.entry(path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => true,
        Ok(()) => dir_is_writable_from(source, path),
        Err(_) => false,
    }
}

/// Whether the source can create files inside `dir` or its nearest existing
/// ancestor, without creating any of the missing cache directories.
pub fn dir_is_writable_from(source: &dyn CacheDirectorySource, dir: &Path) -> bool {
    for candidate in dir.ancestors() {
        match source.entry(candidate) {
            Ok(()) => return source.files().is_directory(candidate) && source.probe(candidate),
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(_) => return false,
        }
    }
    false
}
