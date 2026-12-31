// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A snapshot of one build root's build files, which a sync takes before
//! its build tool starts and compares before it publishes, so a model is
//! never published for files the tool didn't read (REQ-0678).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use rustc_hash::FxHashSet;

use super::config::ProjectConfig;
use super::hashes;

/// The build files of one build root as they were at one moment: what a
/// sync's build tool is about to read, or what the model it produced names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct BuildFiles {
    /// Each file's digest, keyed as
    /// [`collect_build_file_hashes`](hashes::collect_build_file_hashes) keys
    /// them.
    pub(super) hashes: BTreeMap<String, String>,
    /// Whether an input couldn't be read, so has no digest above.
    pub(super) unreadable: bool,
    /// The canonical path of each file hashed.
    files: FxHashSet<PathBuf>,
}

impl BuildFiles {
    /// The build files of `root` now, with those the model `config` names.
    pub(super) fn read(root: &Path, config: Option<&ProjectConfig>) -> Self {
        let (states, files) = hashes::hashed_build_files(root, config);
        Self {
            hashes: hashes::digests(&states),
            unreadable: hashes::holds_unreadable(&states),
            files,
        }
    }

    /// Whether every file of `self` that none of `snapshots` holds was last
    /// modified before `instant`. A snapshot vouches for the files it holds
    /// by their digests; a file only a new model names was in no snapshot
    /// when its build ran, so its time stands in. An equal time counts as
    /// modified since, and so does a time that can't be read, because taking
    /// a changed build file for an unchanged one keeps a stale model and the
    /// reverse only costs a build run.
    pub(super) fn unheld_older_than<'a>(
        &self,
        snapshots: impl IntoIterator<Item = &'a BuildFiles>,
        instant: SystemTime,
    ) -> bool {
        let snapshots: Vec<&BuildFiles> = snapshots.into_iter().collect();
        self.files
            .iter()
            .filter(|file| !snapshots.iter().any(|held| held.files.contains(*file)))
            .all(|file| {
                std::fs::metadata(file)
                    .and_then(|meta| meta.modified())
                    .is_ok_and(|modified| modified < instant)
            })
    }

    /// Whether `snapshots` together hold every file of `self`.
    pub(super) fn held_by<'a>(&self, snapshots: impl IntoIterator<Item = &'a BuildFiles>) -> bool {
        let snapshots: Vec<&BuildFiles> = snapshots.into_iter().collect();
        self.files
            .iter()
            .all(|file| snapshots.iter().any(|held| held.files.contains(file)))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn write(root: &Path, rel: &str, content: &str) {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }

    /// A snapshot holds a file by its path and vouches for it by its digest:
    /// an edit or a deletion makes the snapshots differ, and a file no
    /// snapshot holds is vouched for only by a time before the instant.
    #[test]
    fn a_snapshot_holds_its_files_and_differs_once_one_changes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(root, "build.gradle.kts", "plugins { java }\n");
        write(root, "gradle.properties", "a=b\n");
        let before = BuildFiles::read(root, None);
        assert_eq!(before, BuildFiles::read(root, None));
        assert!(before.held_by([&before]));

        std::fs::remove_file(root.join("gradle.properties")).unwrap();
        let deleted = BuildFiles::read(root, None);
        assert_ne!(before, deleted);
        assert!(deleted.held_by([&before]));
        assert!(!before.held_by([&deleted]));

        write(root, "settings.gradle.kts", "rootProject.name = \"a\"\n");
        let added = BuildFiles::read(root, None);
        assert!(!added.held_by([&before]));
        let later = SystemTime::now() + Duration::from_secs(60);
        let earlier = SystemTime::now() - Duration::from_secs(60);
        assert!(added.unheld_older_than([&before], later));
        assert!(!added.unheld_older_than([&before], earlier));
        assert!(
            added.unheld_older_than([&added], earlier),
            "a held file needs no time"
        );
    }
}
