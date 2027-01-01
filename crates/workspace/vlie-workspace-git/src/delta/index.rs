// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a worktree's Git index says about its files, and whether it still holds.

use std::ffi::OsString;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use gix_index::entry::{Flags, Mode, Stage, Stat, stat};
use gix_index::hash::{Kind, ObjectId};
use rustc_hash::FxHashSet;

use vlie_core::path_from_bytes;
use vlie_project_model::GitDirs;

/// The largest single allocation a damaged index may ask the decoder for.
/// Far above the index of the largest repositories.
const ALLOCATION_LIMIT: usize = 1 << 30;

/// The entries of one worktree's index under one root, by path relative to it.
pub(super) struct Index {
    /// In the byte order of the paths, which is the index's own.
    entries: Vec<(OsString, Tracked)>,
    submodules: FxHashSet<PathBuf>,
    /// Every tracked `.gitattributes`, relative to the top of the worktree.
    attribute_files: Vec<PathBuf>,
    /// When the index was written, which decides whether an entry is racy.
    written: filetime::FileTime,
}

struct Tracked {
    stat: Stat,
    /// The blob the file held when `stat` was taken, or `None` when the entry
    /// records none for the file: a symlink, a conflict or an intent to add.
    blob: Option<ObjectId>,
}

impl Index {
    /// The index of the worktree `dirs`, limited to the files under `root`.
    /// `None` when it cannot be read: missing, damaged, of a version or hash
    /// kind the decoder does not know, or naming a path outside the worktree.
    pub(super) fn read(dirs: &GitDirs, root: &Path) -> Option<Index> {
        let path = dirs.git_dir.join("index");
        let options = gix_index::decode::Options {
            alloc_limit_bytes: Some(ALLOCATION_LIMIT),
            ..Default::default()
        };
        let file = match gix_index::File::at(&path, Kind::Sha1, false, options) {
            Ok(file) => file,
            Err(error) => {
                tracing::debug!(index = %path.display(), %error, "cannot read the Git index");
                return None;
            }
        };
        let prefix = root.strip_prefix(&dirs.top).ok()?;
        let mut index = Index {
            entries: Vec::with_capacity(file.entries().len()),
            submodules: FxHashSet::default(),
            attribute_files: Vec::new(),
            written: file.timestamp(),
        };
        for entry in file.entries() {
            // A sparse index's directory entry stands for files that are not
            // checked out.
            if entry.mode == Mode::DIR {
                continue;
            }
            let name = entry.path(&file);
            if name.contains(&0)
                || name
                    .split(|&byte| byte == b'/')
                    .any(|part| matches!(part, b"" | b"." | b".."))
            {
                return None;
            }
            let full = path_from_bytes(name);
            if full
                .components()
                .any(|component| !matches!(component, std::path::Component::Normal(_)))
            {
                return None;
            }
            if full
                .file_name()
                .is_some_and(|name| name == ".gitattributes")
            {
                index.attribute_files.push(full.clone());
            }
            let Ok(relative) = full.strip_prefix(prefix) else {
                continue;
            };
            if entry.mode == Mode::COMMIT {
                index.submodules.insert(relative.to_path_buf());
                continue;
            }
            let recorded = matches!(entry.mode, Mode::FILE | Mode::FILE_EXECUTABLE)
                && entry.stage() == Stage::Unconflicted
                && !entry.flags.contains(Flags::INTENT_TO_ADD);
            // The stages of a conflict repeat a path, none with a blob.
            index.entries.push((
                relative.as_os_str().to_os_string(),
                Tracked {
                    stat: entry.stat,
                    blob: recorded.then_some(entry.id),
                },
            ));
        }
        // Already so for an index Git wrote.
        index.entries.sort_by(|a, b| a.0.cmp(&b.0));
        Some(index)
    }

    /// The paths of the tracked files.
    pub(super) fn paths(&self) -> impl Iterator<Item = &Path> {
        self.entries.iter().map(|(path, _)| Path::new(path))
    }

    /// The paths of the submodules.
    pub(super) fn submodules(&self) -> impl Iterator<Item = &PathBuf> {
        self.submodules.iter()
    }

    /// The `.gitattributes` files of the whole worktree.
    pub(super) fn attribute_files(&self) -> impl Iterator<Item = &PathBuf> {
        self.attribute_files.iter()
    }

    /// The blob of the file at `relative` with the metadata `now`, when the
    /// index entry is neither stale nor racy.
    fn blob(&self, relative: &Path, now: &Stat) -> Option<ObjectId> {
        let relative = relative.as_os_str();
        let at = self
            .entries
            .binary_search_by(|(path, _)| path.as_os_str().cmp(relative))
            .ok()?;
        let (_, tracked) = &self.entries[at];
        let options = stat::Options {
            use_nsec: true,
            ..Default::default()
        };
        (tracked.stat.matches(now, options) && !tracked.stat.is_racy(self.written, options))
            .then_some(tracked.blob)
            .flatten()
    }
}

/// What the disk and the index know about one file without reading it.
pub(super) struct Probe {
    pub(super) len: u64,
    pub(super) mtime: Option<SystemTime>,
    /// The blob the file holds, when the index vouches for it.
    pub(super) blob: Option<ObjectId>,
    /// Whether the path on disk is a symbolic link.
    pub(super) is_symlink: bool,
}

impl Probe {
    /// Probe the file at `path`, which is `relative` in its worktree. `None`
    /// when no regular file is there, through a symlink or not.
    pub(super) fn of(
        path: &Path,
        relative: &Path,
        index: Option<&Index>,
    ) -> io::Result<Option<Probe>> {
        let link = match gix_index::fs::Metadata::from_path_no_follow(path) {
            Ok(metadata) => metadata,
            Err(error) if is_absent(&error) => return Ok(None),
            Err(error) => return Err(error),
        };
        if link.is_file() {
            let blob = index.and_then(|index| {
                let now = Stat::from_fs(&link).ok()?;
                index.blob(relative, &now)
            });
            return Ok(Some(Probe {
                len: link.len(),
                mtime: link.modified(),
                blob,
                is_symlink: false,
            }));
        }
        if !link.is_symlink() {
            return Ok(None);
        }
        match fs::metadata(path) {
            Ok(target) if target.is_file() => Ok(Some(Probe {
                len: target.len(),
                mtime: target.modified().ok(),
                blob: None,
                is_symlink: true,
            })),
            Ok(_) => Ok(None),
            Err(error) if is_absent(&error) || is_symlink_loop(&error) => Ok(None),
            Err(error) => Err(error),
        }
    }
}

fn is_absent(error: &io::Error) -> bool {
    matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory)
}

fn is_symlink_loop(error: &io::Error) -> bool {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    const LOOP_ERR: i32 = 40;
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
    ))]
    const LOOP_ERR: i32 = 62;
    #[cfg(windows)]
    const LOOP_ERR: i32 = 1921;
    #[cfg(any(
        target_os = "linux",
        target_os = "android",
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        windows,
    ))]
    {
        error.raw_os_error() == Some(LOOP_ERR)
    }
    #[cfg(not(any(
        target_os = "linux",
        target_os = "android",
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        windows,
    )))]
    {
        let _ = error;
        false
    }
}
