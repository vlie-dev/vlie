// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Where discovery finds a workspace's sources, kept after the scan so a
//! file that appears later joins the workspace by the same rules and in the
//! same place the next scan gives it.
//!
//! Discovery walks each module's roots in module order, each root in file
//! name order, and the first root that walks and compiles a file claims it.
//! The workspace's file list keeps that order, because when two files
//! declare one type the earlier wins (REQ-8540), and the workspace
//! declaration fingerprint hashes the files in it. A file the editor opened
//! or a watcher reported must therefore land where the scan would put it,
//! or a restart would see another order and resolve everything again
//! (REQ-9895).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_common::{ContentHash, Undecodable};
use walkdir::WalkDir;

use vlie_project::sync::SourceFilter;
use vlie_salsa::FileId;
use vlie_vfs::{DiskReader, ExclusionSet, FileLanguage, Vfs};

/// The roots one or more scans walked, in walk order.
#[derive(Clone, Debug, Default)]
pub(crate) struct SourceOrder {
    roots: Vec<LayoutRoot>,
    /// How many workspace folders the layout holds.
    folders: usize,
}

#[derive(Clone, Debug)]
struct LayoutRoot {
    /// The workspace folder whose scan walked the root.
    folder: usize,
    /// The root as named by the model or convention detection.
    requested: PathBuf,
    /// The canonical root, as the walk read it.
    path: PathBuf,
    /// Whether the build names the root, so the build-output exclusions
    /// don't apply below it.
    trusted: bool,
    /// Whether only Java files on it count, as on a source path.
    java_only: bool,
    /// The files under the root the build's compiler compiles.
    filter: SourceFilter,
}

/// Where a file stands in the workspace's order: its folder, whether it is
/// a further compilation view (which every scan lists after the folder's
/// files), its root's rank and its path under the root.
type Order<'a> = (usize, bool, usize, &'a Path);

/// Only the decoded identity discovery needs when comparing source copies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SourceFingerprint {
    Loaded {
        hash: ContentHash,
        undecodable: Option<Arc<Undecodable>>,
    },
    TooLarge,
    Unreadable(std::io::ErrorKind),
}

impl SourceFingerprint {
    pub(crate) fn read(reader: &DiskReader, path: &Path) -> Self {
        match reader.read(path) {
            Ok(vlie_vfs::DiskRead::Loaded {
                hash, undecodable, ..
            }) => Self::Loaded { hash, undecodable },
            Ok(vlie_vfs::DiskRead::TooLarge) => Self::TooLarge,
            Err(error) => Self::Unreadable(error.kind()),
        }
    }

    pub(crate) fn from_known(known: &vlie_vfs::KnownFile) -> Option<Self> {
        (!known.hash.is_unknown()).then(|| Self::Loaded {
            hash: known.hash,
            undecodable: known.undecodable.clone(),
        })
    }
}

impl SourceOrder {
    pub(crate) fn roots_match(&self) -> bool {
        self.roots.iter().all(|root| {
            root.requested
                .canonicalize()
                .unwrap_or_else(|_| root.requested.clone())
                == root.path
        })
    }

    /// Rebase every root from `from` to `to`, returning `None` if any root
    /// lies outside `from`.
    pub(crate) fn rebase(&self, from: &Path, to: &Path) -> Option<Self> {
        let roots = self
            .roots
            .iter()
            .map(|root| {
                let rel_req = root.requested.strip_prefix(from).ok()?;
                let rel_path = root.path.strip_prefix(from).ok()?;
                Some(LayoutRoot {
                    folder: root.folder,
                    requested: to.join(rel_req),
                    path: to.join(rel_path),
                    trusted: root.trusted,
                    java_only: root.java_only,
                    filter: root.filter.clone(),
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            roots,
            folders: self.folders,
        })
    }

    /// Walk the same roots and compiler filters as discovery, including paths
    /// that deduplication may have omitted. No source text is read.
    pub(crate) fn candidate_paths(
        &self,
        reader: &DiskReader,
        unread: &mut Vec<PathBuf>,
    ) -> BTreeSet<PathBuf> {
        let mut covered: FxHashMap<&Path, bool> = FxHashMap::default();
        let mut paths = Vec::new();
        for root in &self.roots {
            if !root.java_only
                && root.filter.is_empty()
                && covered
                    .get(root.path.as_path())
                    .is_some_and(|&prev_trusted| prev_trusted || !root.trusted)
            {
                continue;
            }
            let walked = if root.trusted {
                crate::bootstrap::walk_source_files(&root.path, unread)
            } else {
                crate::bootstrap::walk_source_files_pruned(&root.path, reader, unread)
            };
            for (path, language) in walked {
                if (!root.java_only || language == FileLanguage::Java)
                    && root
                        .filter
                        .admits(path.strip_prefix(&root.path).unwrap_or(&path))
                    && reader.admits(&path, root.trusted)
                {
                    paths.push(path);
                }
            }
            if !root.java_only && root.filter.is_empty() {
                covered
                    .entry(root.path.as_path())
                    .and_modify(|prev| *prev |= root.trusted)
                    .or_insert(root.trusted);
            }
        }
        vlie_vfs::scan_source_names(paths).collect()
    }

    /// Return `true` if any walked, admitted source file under these roots is
    /// missing from `known_rels` (relative to `workspace_root`), or if a walk
    /// encounters a symlink or I/O error other than confirmed absence that requires full
    /// seeded discovery.
    pub(crate) fn has_unlisted_source(
        &self,
        workspace_root: &Path,
        reader: &DiskReader,
        known_rels: &FxHashSet<&Path>,
    ) -> bool {
        let mut covered: FxHashMap<&Path, bool> = FxHashMap::default();
        for root in &self.roots {
            if !root.java_only
                && root.filter.is_empty()
                && covered
                    .get(root.path.as_path())
                    .is_some_and(|&prev_trusted| prev_trusted || !root.trusted)
            {
                continue;
            }
            match std::fs::metadata(&root.path) {
                Ok(metadata) if metadata.is_dir() => {}
                Ok(_) => continue,
                Err(error) if vlie_vfs::is_confirmed_absent(error.kind()) => continue,
                Err(_) => return true,
            }
            let walk = WalkDir::new(&root.path)
                .follow_links(false)
                .into_iter()
                .filter_entry(|entry| {
                    vlie_common::cancellation::checkpoint();
                    if entry.depth() > 0 && entry.file_type().is_dir() {
                        if !root.trusted
                            && matches!(
                                entry.file_name().to_str(),
                                Some(".git" | ".vlie" | ".gradle" | "node_modules")
                            )
                        {
                            return false;
                        }
                        if covered
                            .get(entry.path())
                            .is_some_and(|&prev_trusted| prev_trusted || !root.trusted)
                        {
                            return false;
                        }
                        if entry.depth() >= 3 {
                            let mut ancestors = entry.path().components().rev().skip(1);
                            if let (Some(parent), Some(grandparent)) =
                                (ancestors.next(), ancestors.next())
                                && !walked_dir(
                                    entry.file_name(),
                                    parent.as_os_str(),
                                    grandparent.as_os_str(),
                                )
                            {
                                return false;
                            }
                        }
                    }
                    true
                });
            for entry in walk {
                let entry = match entry {
                    Ok(entry) => entry,
                    Err(error) => {
                        let gone = error
                            .io_error()
                            .is_some_and(|io| vlie_vfs::is_confirmed_absent(io.kind()));
                        if !gone {
                            return true;
                        }
                        continue;
                    }
                };
                let ft = entry.file_type();
                if ft.is_symlink() {
                    return true;
                }
                if !ft.is_file() {
                    continue;
                }
                let path = entry.path();
                let Some(language) = walked_language(path) else {
                    continue;
                };
                if root.java_only && language != FileLanguage::Java {
                    continue;
                }
                let rel_under_root = path.strip_prefix(&root.path).unwrap_or(path);
                if !root.filter.admits(rel_under_root) || !reader.admits(path, root.trusted) {
                    continue;
                }
                let Ok(rel) = path.strip_prefix(workspace_root) else {
                    return true;
                };
                if !known_rels.contains(rel) {
                    return true;
                }
            }
            if !root.java_only && root.filter.is_empty() {
                covered
                    .entry(root.path.as_path())
                    .and_modify(|prev| *prev |= root.trusted)
                    .or_insert(root.trusted);
            }
        }
        false
    }

    /// Record a root the scan walks next.
    pub(crate) fn push_root(
        &mut self,
        requested: PathBuf,
        path: PathBuf,
        trusted: bool,
        java_only: bool,
        filter: SourceFilter,
    ) {
        self.roots.push(LayoutRoot {
            folder: 0,
            requested,
            path,
            trusted,
            java_only,
            filter,
        });
        self.folders = self.folders.max(1);
    }

    /// Follow this layout with the layout of the next workspace folder's
    /// scan, whose files the workspace lists after this one's.
    pub(crate) fn append(&mut self, next: SourceOrder) {
        let folder = self.folders;
        self.roots.extend(next.roots.into_iter().map(|mut root| {
            root.folder += folder;
            root
        }));
        self.folders += next.folders;
    }

    /// The rank of the root that claims `path` and that root, as the walk
    /// finds it: the first root that holds the file, walks into its
    /// directory and compiles it.
    fn claim<'a>(&self, path: &'a Path) -> Option<(usize, &LayoutRoot, &'a Path)> {
        let language = walked_language(path)?;
        self.roots.iter().enumerate().find_map(move |(rank, root)| {
            let relative = path.strip_prefix(&root.path).ok()?;
            let walked = (!root.java_only || language == FileLanguage::Java)
                && walked_below(relative)
                && (root.filter.is_empty() || root.filter.admits(relative));
            walked.then_some((rank, root, relative))
        })
    }

    /// Whether the scan would index the source file at `path`, a canonical
    /// path: a root claims it, and unless the build names that root, no
    /// build-output exclusion of `reader` covers it.
    pub(crate) fn admits(&self, path: &Path, reader: &DiskReader) -> bool {
        self.claim(path)
            .is_some_and(|(_, root, _)| reader.admits(path, root.trusted))
    }

    /// Where `file` stands in the scan's order, or `None` for a file no root
    /// claims, which goes last.
    pub(crate) fn order<'a>(&self, vfs: &'a Vfs, file: FileId) -> Option<Order<'a>> {
        let path = vfs.file_path(file);
        let (rank, root, relative) = self.claim(path)?;
        let view = vfs.file_of(file) != file;
        Some((root.folder, view, rank, relative))
    }

    /// The position in `files` the scan gives `file`: before the first file
    /// that follows it in the scan's order.
    pub(crate) fn position(&self, vfs: &Vfs, files: &[FileId], file: FileId) -> usize {
        let Some(order) = self.order(vfs, file) else {
            return files.len();
        };
        files
            .iter()
            .position(|&other| self.order(vfs, other).is_none_or(|o| o > order))
            .unwrap_or(files.len())
    }
}

/// The language a walk gives the file at `path`, or `None` for a file it
/// skips: one of no source language, or a build script, which is never
/// ordinary source whichever root holds it.
pub(crate) fn walked_language(path: &Path) -> Option<FileLanguage> {
    let language = FileLanguage::from_path(path);
    (language != FileLanguage::Unknown && !ExclusionSet::names_build_config(path))
        .then_some(language)
}

/// Whether the walk descends to a file at `relative` below its root: no
/// directory on the way is a non-source directory of a `src/main` or
/// `src/test` strictly inside the root, such as `src/main/resources`.
pub(crate) fn walked_below(relative: &Path) -> bool {
    let Some(parent) = relative.parent() else {
        return true;
    };
    // The walk filters a directory at depth three or more, whose parent and
    // grandparent then lie inside the root.
    let mut grandparent = None;
    let mut prev = None;
    for dir in parent.iter() {
        if let (Some(gp), Some(p)) = (grandparent, prev)
            && !walked_dir(dir, p, gp)
        {
            return false;
        }
        grandparent = prev;
        prev = Some(dir);
    }
    true
}

/// Whether the walk enters directory `name`, at depth three or more, below
/// `parent` and `grandparent`.
pub(crate) fn walked_dir(
    name: &std::ffi::OsStr,
    parent: &std::ffi::OsStr,
    grandparent: &std::ffi::OsStr,
) -> bool {
    const RECOGNIZED_SRC_SUBDIRS: &[&str] = &["java", "kotlin"];
    if name
        .to_str()
        .is_none_or(|name| RECOGNIZED_SRC_SUBDIRS.contains(&name))
    {
        return true;
    }
    !((parent == "main" || parent == "test") && grandparent == "src")
}
