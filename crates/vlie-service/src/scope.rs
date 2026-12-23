// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a workspace-wide search reads (SPC-0270): the workspace's own
//! files, those and the dependencies on the classpath, or the files under
//! one source root.

use std::path::{Path, PathBuf};

use rustc_hash::FxHashSet;
use vlie_common::FileId;
use vlie_salsa::Db;

/// The part of the project a workspace symbol or text search reads.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SearchScope {
    /// Every file of the workspace's modules.
    #[default]
    Workspace,
    /// The workspace's files and the classpath's dependencies: their
    /// types and their public and protected members for a symbol search,
    /// and the sources attached to their archives for a text search.
    WorkspaceAndDeps,
    /// The workspace's files under one directory, such as a module's source
    /// root, given as the path the workspace records files by.
    SourceRoot(PathBuf),
}

impl SearchScope {
    /// Whether the search reads the classpath's dependencies too.
    pub fn includes_dependencies(&self) -> bool {
        matches!(self, SearchScope::WorkspaceAndDeps)
    }

    /// The workspace files the scope keeps, or `None` when it keeps every
    /// one, so a search over the whole workspace builds no set.
    pub(crate) fn files(&self, db: &dyn Db) -> Option<FxHashSet<FileId>> {
        let SearchScope::SourceRoot(root) = self else {
            return None;
        };
        let files = db
            .workspace()
            .map(|w| w.files(db).to_vec())
            .unwrap_or_default();
        Some(
            files
                .into_iter()
                .filter(|&file| {
                    db.lookup_file(file)
                        .is_some_and(|source| is_under(source.path(db), root))
                })
                .collect(),
        )
    }
}

/// Whether the logical path `path` names a file under the directory `root`.
fn is_under(path: &str, root: &Path) -> bool {
    let root = vlie_common::logical_path(root);
    let root = root.trim_end_matches('/');
    path.strip_prefix(root)
        .is_some_and(|rest| rest.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_under_its_directories_only() {
        let root = Path::new("/w/core/src");
        assert!(is_under("/w/core/src/p/A.java", root));
        assert!(!is_under("/w/core/srcgen/p/A.java", root));
        assert!(!is_under("/w/core/src", root));
        assert!(is_under("/w/core/src/A.java", Path::new("/w/core/src/")));
    }
}
