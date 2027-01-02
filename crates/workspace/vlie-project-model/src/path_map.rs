// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checked filesystem path mappings for a daemon attachment.

use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

pub use vlie_core::{canonical_target, require_under};

use crate::discovery::{DiskPathIdentitySource, PathIdentitySource};
use crate::trust::strip_verbatim_prefix;
use vlie_core::path::canonical_target_from;

/// A client path prefix and the canonical directory that represents it on the daemon.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Mapping {
    client: PathBuf,
    daemon: PathBuf,
}

/// A bidirectional mapping between the client's and daemon's filesystems.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathMap {
    entries: Vec<Mapping>,
}

impl PathMap {
    /// Validate declarations in `client_root:daemon_root` form. Both roots must be absolute,
    /// and the daemon root must be an existing directory. Longest component prefixes win.
    ///
    /// # Errors
    /// Returns an error for malformed declarations, duplicate roots or an inaccessible daemon root.
    pub fn new(declarations: &[String]) -> io::Result<Self> {
        Self::new_from(&DiskPathIdentitySource, declarations)
    }

    /// Apply the path policy using supplied identity observations.
    ///
    /// # Errors
    /// Returns an error for invalid declarations or inaccessible mapping roots.
    pub fn new_from(
        identity: &dyn PathIdentitySource,
        declarations: &[String],
    ) -> io::Result<Self> {
        let mut entries: Vec<Mapping> = Vec::new();
        for declaration in declarations {
            let (client, daemon) = split_declaration(declaration)
                .ok_or_else(|| invalid("path map must be client_root:daemon_root"))?;
            let (client, daemon) = (PathBuf::from(client), PathBuf::from(daemon));
            validate_client_absolute(&client)?;
            validate_absolute(&daemon)?;
            if client
                .components()
                .chain(daemon.components())
                .any(|part| matches!(part, Component::ParentDir))
            {
                return Err(invalid("path map roots must not contain parent components"));
            }
            let client = normalize_client(&client)?;
            let daemon = identity.canonicalize(&daemon)?;
            if !identity.is_directory(&daemon) {
                return Err(invalid("path map daemon root must be a directory"));
            }
            if entries
                .iter()
                .any(|entry| entry.client == client || entry.daemon == daemon)
            {
                return Err(invalid("duplicate root in path map"));
            }
            entries.push(Mapping { client, daemon });
        }
        entries.sort_by_key(|entry| std::cmp::Reverse(entry.client.components().count()));
        Ok(Self { entries })
    }

    /// Whether a client has supplied explicit path mappings.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The canonical daemon directory for each declared prefix.
    pub fn daemon_roots(&self) -> impl Iterator<Item = &Path> {
        self.entries.iter().map(|entry| entry.daemon.as_path())
    }

    /// Translate an absolute client path, resolving existing symlinks before returning it.
    /// With an empty map, the path names the same filesystem.
    ///
    /// # Errors
    /// Returns an error if the path is invalid, unmapped, or escapes its mapped directory.
    pub fn to_daemon(&self, path: &Path) -> io::Result<PathBuf> {
        self.to_daemon_from(&DiskPathIdentitySource, path)
    }

    /// Apply the path policy using supplied identity observations.
    ///
    /// # Errors
    /// Returns an error when the path is invalid, unmapped, or escapes its mapped root.
    pub fn to_daemon_from(
        &self,
        identity: &dyn PathIdentitySource,
        path: &Path,
    ) -> io::Result<PathBuf> {
        if self.is_empty() {
            return canonical_target_from(identity, path);
        }
        let path = normalize_client(path)?;
        for entry in &self.entries {
            if let Ok(suffix) = path.strip_prefix(&entry.client) {
                let target =
                    canonical_target_from(identity, &vlie_core::join_path(&entry.daemon, suffix))?;
                require_under(&target, std::iter::once(entry.daemon.as_path()))?;
                return Ok(target);
            }
        }
        Err(invalid(format!("unmapped client path {}", path.display())))
    }

    /// The client and daemon path prefixes for presentation of CLI output.
    pub fn prefixes(&self) -> impl Iterator<Item = (&Path, &Path)> {
        self.entries
            .iter()
            .map(|entry| (entry.client.as_path(), entry.daemon.as_path()))
    }

    /// Translate an absolute daemon path into the client's filesystem.
    ///
    /// # Errors
    /// Returns an error if no declaration covers the path.
    pub fn to_client(&self, path: &Path) -> io::Result<PathBuf> {
        self.to_client_from(&DiskPathIdentitySource, path)
    }

    /// Apply the path policy using supplied identity observations.
    ///
    /// # Errors
    /// Returns an error when the path is invalid or has no matching client path.
    pub fn to_client_from(
        &self,
        identity: &dyn PathIdentitySource,
        path: &Path,
    ) -> io::Result<PathBuf> {
        validate_absolute(path)?;
        if self.is_empty() {
            return Ok(path.to_path_buf());
        }
        // Resolve symlinks / `.` / `..` first so non-canonical daemon paths
        // match declared canonical roots cleanly.
        let resolved = canonical_target_from(identity, path)?;
        let plain = strip_verbatim_prefix(&resolved);
        let client = self
            .entries
            .iter()
            .filter_map(|entry| {
                let root = strip_verbatim_prefix(&entry.daemon);
                plain.strip_prefix(&root).ok().map(|suffix| (entry, suffix))
            })
            .max_by_key(|(entry, _)| entry.daemon.components().count())
            .map(|(entry, suffix)| entry.client.join(suffix))
            .ok_or_else(|| invalid(format!("unmapped daemon path {}", path.display())))?;
        let client = normalize_client(&client)?;
        if self.to_daemon_from(identity, &client)? != resolved {
            return Err(invalid(format!(
                "daemon path {} is shadowed by another mapping",
                path.display()
            )));
        }
        Ok(client)
    }
}

/// The worker-local environment entry carrying the daemon-validated attachment.
pub const SESSION_PATHS_VAR: &str = "VLIE_INTERNAL_SESSION_PATHS";

/// The paths a single daemon attachment may use, in daemon coordinates.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SessionPaths {
    map: PathMap,
    client_directory: PathBuf,
    root: PathBuf,
    libraries: Vec<PathBuf>,
}

impl SessionPaths {
    /// Establish a session with a canonical workspace root and authorized mapped libraries.
    /// An empty authorization list leaves workspace admission unrestricted.
    ///
    /// # Errors
    /// Returns an error when the root or any mapping names an unauthorized directory.
    pub fn attach(
        map: PathMap,
        client_directory: PathBuf,
        project: &Path,
        allowed: &[PathBuf],
        library_roots: &[PathBuf],
    ) -> io::Result<Self> {
        Self::attach_from(
            &DiskPathIdentitySource,
            map,
            client_directory,
            project,
            allowed,
            library_roots,
        )
    }

    /// Establish an attachment with supplied identity observations.
    ///
    /// # Errors
    /// Returns an error if the workspace or a mapping cannot be admitted.
    pub fn attach_from(
        identity: &dyn PathIdentitySource,
        map: PathMap,
        client_directory: PathBuf,
        project: &Path,
        allowed: &[PathBuf],
        library_roots: &[PathBuf],
    ) -> io::Result<Self> {
        validate_client_absolute(&client_directory)?;
        let root = map.to_daemon_from(identity, &join_client(&client_directory, project))?;
        if !identity.is_directory(&root) {
            return Err(invalid("workspace root must be an existing directory"));
        }
        if !allowed.is_empty() {
            require_under(&root, allowed.iter().map(PathBuf::as_path))?;
        }
        let mut libraries = Vec::new();
        for mapped in map.daemon_roots() {
            if root.starts_with(mapped) || mapped.starts_with(&root) {
                continue;
            }
            if !allowed.is_empty() || !library_roots.is_empty() {
                require_under(mapped, library_roots.iter().map(PathBuf::as_path))?;
            }
            libraries.push(mapped.to_path_buf());
        }
        Ok(Self {
            map,
            client_directory,
            root,
            libraries,
        })
    }

    /// The canonical daemon-side workspace directory.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The path map for the connection.
    pub fn map(&self) -> &PathMap {
        &self.map
    }

    /// Translate a CLI path relative to the original client working directory.
    ///
    /// # Errors
    /// Returns an error for paths outside the session's workspace and mapped library roots.
    pub fn client_target(&self, path: &Path) -> io::Result<PathBuf> {
        self.client_target_from(&DiskPathIdentitySource, path)
    }

    /// Apply the path policy using supplied identity observations.
    ///
    /// # Errors
    /// Returns an error if the client path is invalid or outside authorized roots.
    pub fn client_target_from(
        &self,
        identity: &dyn PathIdentitySource,
        path: &Path,
    ) -> io::Result<PathBuf> {
        let target = self
            .map
            .to_daemon_from(identity, &join_client(&self.client_directory, path))?;
        self.check_target_from(identity, &target)?;
        Ok(target)
    }

    /// Translate a path in a project model, whose relative paths are relative to its root.
    ///
    /// # Errors
    /// Returns an error for paths outside the workspace and mapped library roots.
    pub fn model_target(&self, model_root: &Path, path: &Path) -> io::Result<PathBuf> {
        self.model_target_from(&DiskPathIdentitySource, model_root, path)
    }

    /// Apply the path policy using supplied identity observations.
    ///
    /// # Errors
    /// Returns an error when translation or target authorization fails.
    pub fn model_target_from(
        &self,
        identity: &dyn PathIdentitySource,
        model_root: &Path,
        path: &Path,
    ) -> io::Result<PathBuf> {
        let target = if client_is_absolute(path) {
            self.map.to_daemon_from(identity, path)?
        } else if self.map.is_empty() {
            canonical_target_from(identity, &vlie_core::join_path(model_root, path))?
        } else {
            let client_root = self.map.to_client_from(identity, model_root)?;
            self.map
                .to_daemon_from(identity, &join_client(&client_root, path))?
        };
        self.check_target_from(identity, &target)?;
        Ok(target)
    }

    /// Translate a model path that must name the workspace itself, rather
    /// than a dependency library. Opening the result still requires a handle.
    /// # Errors
    /// Returns an error if translation or workspace containment fails.
    pub fn workspace_model_target(&self, model_root: &Path, path: &Path) -> io::Result<PathBuf> {
        self.workspace_model_target_from(&DiskPathIdentitySource, model_root, path)
    }

    /// Apply the path policy using supplied identity observations.
    ///
    /// # Errors
    /// Returns an error when translation or workspace containment fails.
    pub fn workspace_model_target_from(
        &self,
        identity: &dyn PathIdentitySource,
        model_root: &Path,
        path: &Path,
    ) -> io::Result<PathBuf> {
        let target = self.model_target_from(identity, model_root, path)?;
        require_under(&target, std::iter::once(self.root.as_path()))?;
        Ok(target)
    }

    /// Recheck a daemon-side target, including symlinks, against the session's authorized roots.
    ///
    /// # Errors
    /// Returns an error for an inaccessible or unauthorized path.
    pub fn check_target(&self, path: &Path) -> io::Result<()> {
        self.check_target_from(&DiskPathIdentitySource, path)
    }

    /// Apply the path policy using supplied identity observations.
    ///
    /// # Errors
    /// Returns an error for an inaccessible or unauthorized path.
    pub fn check_target_from(
        &self,
        identity: &dyn PathIdentitySource,
        path: &Path,
    ) -> io::Result<()> {
        let target = canonical_target_from(identity, path)?;
        require_under(
            &target,
            std::iter::once(self.root.as_path()).chain(self.libraries.iter().map(PathBuf::as_path)),
        )
    }

    /// Require a write or workspace attachment to stay within the workspace itself.
    ///
    /// # Errors
    /// Returns an error for an inaccessible or unauthorized path.
    pub fn check_workspace(&self, path: &Path) -> io::Result<()> {
        self.check_workspace_from(&DiskPathIdentitySource, path)
    }

    /// Apply the path policy using supplied identity observations.
    ///
    /// # Errors
    /// Returns an error for an inaccessible path or a path outside the workspace.
    pub fn check_workspace_from(
        &self,
        identity: &dyn PathIdentitySource,
        path: &Path,
    ) -> io::Result<()> {
        let target = canonical_target_from(identity, path)?;
        require_under(&target, std::iter::once(self.root.as_path()))
    }

    /// Retrieve the attachment supplied to a daemon worker. A standalone engine has none.
    ///
    /// # Errors
    /// Returns an error if the worker's attachment cannot be decoded.
    pub fn in_worker() -> io::Result<Option<&'static Self>> {
        static SESSION: OnceLock<Result<Option<SessionPaths>, String>> = OnceLock::new();
        match SESSION.get_or_init(|| match std::env::var(SESSION_PATHS_VAR) {
            Ok(value) => serde_json::from_str(&value)
                .map(Some)
                .map_err(|error| error.to_string()),
            Err(std::env::VarError::NotPresent) => Ok(None),
            Err(error) => Err(error.to_string()),
        }) {
            Ok(session) => Ok(session.as_ref()),
            Err(error) => Err(io::Error::other(error.clone())),
        }
    }

    /// Install this worker's filesystem scope before starting analysis or scanning threads.
    ///
    /// # Errors
    /// Returns an error when the process already has a scope.
    pub fn install(&self) -> io::Result<()> {
        vlie_runtime::filesystem::install(self.root.clone(), self.libraries.clone())
    }
}

/// What precedes the drive letter or `UNC\` of a Windows verbatim path.
const VERBATIM: &str = r"\\?\";

/// The client's and the daemon's root in `declaration`. The colon after the drive letter of a
/// Windows client root, plain or verbatim, belongs to that root.
pub fn split_declaration(declaration: &str) -> Option<(&str, &str)> {
    let start = if declaration.starts_with(VERBATIM) {
        VERBATIM.len()
    } else {
        0
    };
    let root = match &declaration.as_bytes()[start..] {
        [drive, b':', ..] if drive.is_ascii_alphabetic() => start + 2,
        _ => start,
    };
    let separator = root + declaration[root..].find(':')?;
    Some((&declaration[..separator], &declaration[separator + 1..]))
}

// A Linux container may name a POSIX root even on a Windows daemon. Such paths are
// lexical client paths, never passed to the daemon filesystem before translation.
fn is_posix_on_windows(path: &Path) -> bool {
    cfg!(windows)
        && matches!(path.components().next(), Some(Component::RootDir))
        && path
            .as_os_str()
            .to_str()
            .is_some_and(|text| text.starts_with('/'))
}

fn client_is_absolute(path: &Path) -> bool {
    path.is_absolute() || is_posix_on_windows(path)
}

fn validate_client_absolute(path: &Path) -> io::Result<()> {
    if !client_is_absolute(path) {
        return Err(invalid(format!(
            "invalid absolute client path {}",
            path.display()
        )));
    }
    Ok(())
}

fn join_client(base: &Path, path: &Path) -> PathBuf {
    if client_is_absolute(path) {
        path.to_path_buf()
    } else {
        base.join(path)
    }
}

/// Resolve client-side dot components lexically before selecting a mapping, because the daemon
/// cannot inspect client-side symlinks. Daemon-side symlinks are resolved only after mapping.
fn normalize_client(path: &Path) -> io::Result<PathBuf> {
    validate_client_absolute(path)?;
    // A file URI and a working directory name the same root without the verbatim prefix.
    let path = &strip_verbatim_prefix(path);
    let posix = is_posix_on_windows(path);
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if normalized.file_name().is_some() {
                    normalized.pop();
                }
            }
            Component::RootDir if posix => normalized.push("/"),
            Component::Normal(name) => {
                // A drive-like component of a POSIX client path cannot become a new Windows
                // prefix when it is joined to a daemon directory.
                if !matches!(
                    Path::new(name).components().next(),
                    Some(Component::Normal(_))
                ) {
                    return Err(invalid("invalid client path component"));
                }
                normalized.push(name);
            }
            component => normalized.push(component.as_os_str()),
        }
    }
    if posix {
        let text = normalized
            .to_str()
            .ok_or_else(|| invalid("non-Unicode POSIX client path"))?;
        Ok(PathBuf::from(text.replace('\\', "/")))
    } else {
        Ok(normalized)
    }
}

fn validate_absolute(path: &Path) -> io::Result<()> {
    if !path.is_absolute() {
        return Err(invalid(format!("invalid absolute path {}", path.display())));
    }
    Ok(())
}

fn invalid(reason: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, reason.into())
}
