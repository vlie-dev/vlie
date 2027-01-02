// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Observations needed to discover build inputs before invoking a build tool.

use std::io;
use std::path::{Path, PathBuf};

use vlie_project_model::discovery::{DiskWorkspaceSource, WorkspaceSource};
use vlie_project_model::trust::{has_vcs_root_marker, strip_verbatim_prefix};
use walkdir::WalkDir;

use crate::build_inputs::resolved;
use crate::input_hash::{BuildInput, hash_build_input};

/// The collector can observe external inputs named by build descriptors as
/// well as authorized workspace configuration and descriptor discovery.
pub trait BuildDiscoverySource {
    /// Workspace-authorized observations for configuration and markers.
    fn workspace(&self) -> &dyn WorkspaceSource;
    /// The configured user configuration path, even when it is absent.
    fn user_config_path(&self) -> Option<PathBuf>;
    /// Resolve an existing path to its physical identity.
    ///
    /// # Errors
    /// Returns an error when the path cannot be resolved.
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf>;
    /// Resolve a path up to its deepest existing ancestor.
    fn resolved(&self, path: &Path) -> PathBuf;
    /// Whether a path resolves to a regular file.
    fn is_file(&self, path: &Path) -> bool;
    /// Whether the final entry is itself a regular file.
    fn is_regular_file_no_follow(&self, path: &Path) -> bool;
    /// Observe the final entry, including a dangling symbolic link.
    ///
    /// # Errors
    /// Returns an error if the entry is missing or inaccessible.
    fn entry_no_follow(&self, path: &Path) -> io::Result<()>;
    /// Whether a directory tree contains any regular file.
    fn has_file_under(&self, directory: &Path) -> bool;
    /// Whether a path resolves to a directory.
    fn is_directory(&self, path: &Path) -> bool;
    /// Whether a directory contains a version-control root marker.
    fn has_vcs_marker(&self, path: &Path) -> bool;
    /// Accessible immediate directory entries, with their full path.
    fn entries(&self, directory: &Path) -> Vec<PathBuf>;
    /// Observe the current input state and regular-file digest.
    fn hash(&self, path: &Path) -> BuildInput;
    /// Read a regular file, returning none for unavailable or nonregular input.
    fn read_bytes(&self, path: &Path) -> Option<Vec<u8>>;

    /// Read a regular file as text, replacing undecodable UTF-8 bytes.
    fn read_text(&self, path: &Path) -> Option<String> {
        Some(String::from_utf8_lossy(&self.read_bytes(path)?).into_owned())
    }

    /// Visit non-directory entries in name order. The root may be a file
    /// or directory link. Links below the root are visited but not traversed.
    /// Ask `enter` before descending into each directory below the root.
    fn walk(&self, root: &Path, enter: &dyn Fn(&Path) -> bool, visit: &mut dyn FnMut(&Path));
}

/// Build discovery backed by the local filesystem.
pub struct DiskBuildDiscoverySource;

impl BuildDiscoverySource for DiskBuildDiscoverySource {
    fn workspace(&self) -> &dyn WorkspaceSource {
        &DiskWorkspaceSource
    }

    fn user_config_path(&self) -> Option<PathBuf> {
        vlie_project_model::config::user_config_path()
    }

    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        path.canonicalize().map(|path| strip_verbatim_prefix(&path))
    }

    fn resolved(&self, path: &Path) -> PathBuf {
        resolved(path)
    }

    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn is_regular_file_no_follow(&self, path: &Path) -> bool {
        std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file())
    }

    fn entry_no_follow(&self, path: &Path) -> io::Result<()> {
        std::fs::symlink_metadata(path).map(|_| ())
    }

    fn has_file_under(&self, directory: &Path) -> bool {
        directory.is_dir()
            && WalkDir::new(directory)
                .into_iter()
                .filter_map(Result::ok)
                .any(|entry| entry.path().is_file())
    }

    fn is_directory(&self, path: &Path) -> bool {
        path.is_dir()
    }

    fn has_vcs_marker(&self, path: &Path) -> bool {
        has_vcs_root_marker(path)
    }

    fn entries(&self, directory: &Path) -> Vec<PathBuf> {
        std::fs::read_dir(directory)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .collect()
    }

    fn hash(&self, path: &Path) -> BuildInput {
        hash_build_input(path)
    }

    fn read_bytes(&self, path: &Path) -> Option<Vec<u8>> {
        vlie_project_model::regular_file::read(path).ok()
    }

    fn walk(&self, root: &Path, enter: &dyn Fn(&Path) -> bool, visit: &mut dyn FnMut(&Path)) {
        let walk = WalkDir::new(root)
            .follow_links(false)
            .sort_by_file_name()
            .into_iter()
            .filter_entry(|entry| {
                entry.depth() == 0 || !entry.file_type().is_dir() || enter(entry.path())
            });
        for entry in walk.filter_map(Result::ok) {
            if !entry.file_type().is_dir() {
                visit(entry.path());
            }
        }
    }
}

pub(super) fn disk_source() -> &'static dyn BuildDiscoverySource {
    &DiskBuildDiscoverySource
}
