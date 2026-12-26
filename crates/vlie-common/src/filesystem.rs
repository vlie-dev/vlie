// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Filesystem authorization at the disk access boundary of daemon workers.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

struct Scope {
    root: PathBuf,
    libraries: Vec<PathBuf>,
}

static SCOPE: OnceLock<Scope> = OnceLock::new();

/// Install the daemon-validated canonical workspace and read-only library grants for this worker.
/// Standalone and shared daemon processes never install a worker scope.
///
/// # Errors
/// Returns an error if a scope is already installed in this process.
pub fn install(root: PathBuf, libraries: Vec<PathBuf>) -> io::Result<()> {
    SCOPE
        .set(Scope { root, libraries })
        .map_err(|_| io::Error::other("filesystem scope already installed"))
}

/// Check a request-derived filesystem read immediately before opening the path.
///
/// # Errors
/// Returns an error when the target cannot be resolved under the worker's authorized roots.
pub fn check_read(path: &Path) -> io::Result<()> {
    if let Some(scope) = SCOPE.get() {
        let target = canonical_target(&std::path::absolute(path)?)?;
        require_under(
            &target,
            std::iter::once(scope.root.as_path())
                .chain(scope.libraries.iter().map(PathBuf::as_path)),
        )?;
    }
    Ok(())
}

/// Check a request-derived filesystem write or configuration lookup under the workspace root.
///
/// # Errors
/// Returns an error when the target is outside the configured workspace.
pub fn check_workspace(path: &Path) -> io::Result<()> {
    if let Some(scope) = SCOPE.get() {
        let target = canonical_target(&std::path::absolute(path)?)?;
        require_under(&target, std::iter::once(scope.root.as_path()))?;
    }
    Ok(())
}

/// Whether this process is a confined daemon worker.
pub fn is_confined() -> bool {
    SCOPE.get().is_some()
}

/// Resolve a target even if the final file or directory has yet to be created.
/// Existing symbolic links, including dangling links, must resolve successfully.
///
/// # Errors
/// Returns the filesystem error or rejects a nonabsolute path.
pub fn canonical_target(path: &Path) -> io::Result<PathBuf> {
    validate_absolute(path)?;
    let mut existing = path;
    let mut missing = Vec::new();
    loop {
        match existing.canonicalize() {
            Ok(mut canonical) => {
                canonical.extend(missing.into_iter().rev());
                return Ok(canonical);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                match existing.symlink_metadata() {
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                    Ok(_) => return Err(error),
                }
                missing.push(
                    existing
                        .file_name()
                        .ok_or_else(|| invalid("unresolved path"))?,
                );
                existing = existing
                    .parent()
                    .ok_or_else(|| invalid("unresolved path"))?;
            }
            Err(error) => return Err(error),
        }
    }
}

/// Require a canonical target to reside under one of the canonical roots.
///
/// # Errors
/// Returns permission denied if no root contains the target.
pub fn require_under<'a>(path: &Path, roots: impl IntoIterator<Item = &'a Path>) -> io::Result<()> {
    if roots.into_iter().any(|root| path.starts_with(root)) {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("path {} is outside the allowed roots", path.display()),
        ))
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
