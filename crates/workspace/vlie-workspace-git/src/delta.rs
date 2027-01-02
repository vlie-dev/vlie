// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The source and build files that differ between two worktrees.
//!
//! When both roots are in Git worktrees whose indexes can be read, a file
//! whose `lstat` still matches its index entry on both sides is compared by
//! the entry's blob id, so it is never read. A stale or unindexed file is
//! read. Otherwise both trees are compared by path, size and mtime, with the
//! content deciding a tie. No `git` process starts and no lock is taken.

mod compare;
mod index;
mod rules;
mod walk;

use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::AtomicUsize;
use std::thread;
use std::time::SystemTime;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_project_model::{GitDirs, discover_git_dirs};
use vlie_vfs::{ExclusionSet, FileLanguage};

use compare::{Change, Comparer, Evidence};
use index::{Index, Probe};
use rules::Conversion;

/// How [`worktree_delta`] compared the two worktrees.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum DeltaMethod {
    /// By the blob ids of the two Git indexes, reading only stale files.
    GitIndex,
    /// By path, size and mtime, because a root has no readable Git index.
    Walk,
}

/// The `.java`, `.kt`, `.kts` and build files that turn one worktree's files
/// into another's, as sorted paths relative to the roots. A rename is a
/// deletion and an addition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorktreeDelta {
    /// Files only the target has.
    pub added: Vec<PathBuf>,
    /// Files both have, with different content.
    pub modified: Vec<PathBuf>,
    /// Files only the base has.
    pub deleted: Vec<PathBuf>,
    /// How the two were compared.
    pub method: DeltaMethod,
    /// How many files were read to compare their content.
    pub files_read: usize,
}

impl WorktreeDelta {
    /// Whether this index-based delta contains exactly the given sorted
    /// modified paths and no additions or deletions.
    pub fn is_index_modification_of(&self, changed: &[PathBuf]) -> bool {
        self.method == DeltaMethod::GitIndex
            && self.modified == changed
            && self.added.is_empty()
            && self.deleted.is_empty()
    }
}

/// One of the two worktrees.
struct Side {
    root: PathBuf,
    /// The Git directories, when `root` lies in a Git worktree.
    git: Option<GitDirs>,
    index: Option<Index>,
}

impl Side {
    fn open(root: &Path) -> io::Result<Side> {
        let root = root.canonicalize()?;
        let dirs = discover_git_dirs(&root);
        let index = dirs.as_ref().and_then(|dirs| Index::read(dirs, &root));
        Ok(Side {
            root,
            git: dirs,
            index,
        })
    }

    /// The file at `relative`, or `None` when there is no file there.
    fn probe(&self, relative: &Path) -> io::Result<Option<Probe>> {
        Probe::of(&self.root.join(relative), relative, self.index.as_ref())
    }
}

/// Metadata observed on both sides for a path the delta found unchanged.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct UnchangedFileStats {
    /// Modification time of the base file when compared.
    pub base_mtime: Option<SystemTime>,
    /// Modification time of the target file when compared.
    pub target_mtime: Option<SystemTime>,
    /// Whether the target path on disk is a symbolic link.
    pub target_symlink: bool,
}

/// [`WorktreeDelta`] together with verified metadata for every unchanged file.
#[derive(Clone, Debug)]
pub struct DetailedWorktreeDelta {
    /// The added, modified, and deleted relative paths.
    pub delta: WorktreeDelta,
    /// Root-relative unchanged paths with their observed base and target stats.
    pub unchanged: FxHashMap<PathBuf, UnchangedFileStats>,
}

/// The delta that turns the files of the worktree at `base` into those of the
/// worktree at `target`, two worktrees of one repository group
/// ([`vlie_project_model::RepoGroupId`]) or two copies of one tree.
///
/// `listed` names files the caller already holds for `base`, relative to it
/// or under it, so those Git ignores, such as generated sources, are compared
/// too. Ignored files that are not listed, tracked or named by a build file
/// are left out.
///
/// # Errors
///
/// Returns the error when a root or a directory under it cannot be read, or a
/// file's metadata cannot.
pub fn worktree_delta(base: &Path, target: &Path, listed: &[PathBuf]) -> io::Result<WorktreeDelta> {
    compute_delta(base, target, listed, false).map(|detailed| detailed.delta)
}

/// Like [`worktree_delta`], also returning the `lstat` metadata already
/// observed for every unchanged file so sibling attach verifies base freshness
/// and seeds target modification times without extra syscalls.
///
/// # Errors
///
/// Returns the error when a root or a directory under it cannot be read, or a
/// file's metadata cannot.
pub fn worktree_delta_detailed(
    base: &Path,
    target: &Path,
    listed: &[PathBuf],
) -> io::Result<DetailedWorktreeDelta> {
    compute_delta(base, target, listed, true)
}

fn compute_delta(
    base: &Path,
    target: &Path,
    listed: &[PathBuf],
    collect_unchanged: bool,
) -> io::Result<DetailedWorktreeDelta> {
    let (mut old, mut new) = both(|| Side::open(base), || Side::open(target))?;
    // What the indexes and the caller name is compared while the walk looks
    // for the files neither names.
    let known = known_paths(&old, &new, base, listed);
    let method = if old.index.is_some() && new.index.is_some() {
        DeltaMethod::GitIndex
    } else {
        DeltaMethod::Walk
    };
    let submodules = submodules(&old, &new);
    let evidence = match method {
        DeltaMethod::GitIndex => evidence(&old, &new),
        DeltaMethod::Walk => {
            old.index = None;
            new.index = None;
            Evidence::Times
        }
    };
    let comparer = Comparer {
        old: &old,
        new: &new,
        evidence,
        reads: AtomicUsize::new(0),
    };
    let (known_batch, found) = both(
        || comparer.compare_all(&known, collect_unchanged),
        || walked_paths(&old, &new, &submodules),
    )?;
    let mut changes = known_batch.changes;
    let unchanged_known = known_batch.unchanged;
    let mut rest = found;
    rest.retain(|path| !contains(&known, path));
    let named = referenced_paths(&old, &new, known.iter().chain(&rest));
    rest.extend(named.into_iter().filter(|path| !contains(&known, path)));
    sort_unique(&mut rest);
    let rest_batch = comparer.compare_all(&rest, collect_unchanged)?;
    changes.extend(rest_batch.changes);
    let unchanged_rest = rest_batch.unchanged;
    changes.sort_unstable_by(|a, b| a.0.cmp(b.0));
    let mut delta = WorktreeDelta {
        added: Vec::new(),
        modified: Vec::new(),
        deleted: Vec::new(),
        method,
        files_read: comparer.reads.into_inner(),
    };
    for (path, change) in changes {
        match change {
            Change::Added => delta.added.push(path.clone()),
            Change::Modified => delta.modified.push(path.clone()),
            Change::Deleted => delta.deleted.push(path.clone()),
        }
    }
    let unchanged = if collect_unchanged {
        let mut map = FxHashMap::with_capacity_and_hasher(
            unchanged_known.len() + unchanged_rest.len(),
            Default::default(),
        );
        for (path, stats) in unchanged_known.into_iter().chain(unchanged_rest) {
            map.insert(path.clone(), stats);
        }
        map
    } else {
        FxHashMap::default()
    };
    Ok(DetailedWorktreeDelta { delta, unchanged })
}

/// Whether `relative` names a build file or build input tracked by the delta.
pub(crate) fn is_build_delta_path(relative: &Path) -> bool {
    ExclusionSet::names_build_config(relative) || vlie_sync_inputs::is_build_input(relative)
}

/// Whether the blob ids of the two indexes can stand for the files' bytes.
fn evidence(old: &Side, new: &Side) -> Evidence {
    let (Some(old_git), Some(new_git)) = (&old.git, &new.git) else {
        return Evidence::Content;
    };
    // The attribute files either index tracks, and the untracked ones that
    // can sit at the roots and above them.
    let mut attributes: Vec<PathBuf> = [old, new]
        .iter()
        .filter_map(|side| side.index.as_ref())
        .flat_map(|index| index.attribute_files().cloned())
        .collect();
    for (side, git) in [(old, old_git), (new, new_git)] {
        if let Ok(prefix) = side.root.strip_prefix(&git.top) {
            attributes.extend(prefix.ancestors().map(|dir| dir.join(".gitattributes")));
        }
    }
    sort_unique(&mut attributes);
    let paths = || attributes.iter().map(PathBuf::as_path);
    let rules = Conversion::read(old_git, paths());
    if rules == Conversion::read(new_git, paths()) {
        Evidence::Blobs {
            rewrites: rules.rewrites_content(),
        }
    } else {
        Evidence::Content
    }
}

/// Run `first` and `second` at once.
fn both<A, B: Send>(
    first: impl FnOnce() -> io::Result<A>,
    second: impl FnOnce() -> io::Result<B> + Send,
) -> io::Result<(A, B)> {
    thread::scope(|scope| {
        let second = scope.spawn(second);
        let first = first();
        let second = second
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
        Ok((first?, second?))
    })
}

/// Whether the delta reports the file at `relative` for its name and place.
fn is_delta_file(relative: &Path) -> bool {
    matches!(
        FileLanguage::from_path(relative),
        FileLanguage::Java | FileLanguage::Kotlin | FileLanguage::KotlinScript
    ) || ExclusionSet::names_build_config(relative)
        || vlie_sync_inputs::is_build_input(relative)
}

/// Whether `paths`, in [`sort_unique`] order, holds `path`.
fn contains(paths: &[PathBuf], path: &Path) -> bool {
    paths
        .binary_search_by(|other| other.as_os_str().cmp(path.as_os_str()))
        .is_ok()
}

/// The inputs that the build files among `paths` name, in either tree.
fn referenced_paths<'a>(
    old: &Side,
    new: &Side,
    paths: impl Iterator<Item = &'a PathBuf> + Clone,
) -> Vec<PathBuf> {
    let mut named =
        vlie_sync_inputs::referenced_build_inputs(&old.root, paths.clone().map(PathBuf::as_path));
    named.extend(vlie_sync_inputs::referenced_build_inputs(
        &new.root,
        paths.map(PathBuf::as_path),
    ));
    named
}

/// Sort `paths` by their bytes, which is much cheaper than [`Path`]'s order by
/// components, and drop the repeats. The stable sort only merges the sorted
/// runs that the indexes hand over.
fn sort_unique(paths: &mut Vec<PathBuf>) {
    paths.sort_by(|a, b| a.as_os_str().cmp(b.as_os_str()));
    paths.dedup_by(|a, b| a.as_os_str() == b.as_os_str());
}

/// The delta files the indexes track and the caller lists, in
/// [`sort_unique`] order.
fn known_paths(old: &Side, new: &Side, base: &Path, listed: &[PathBuf]) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for index in [old, new].iter().filter_map(|side| side.index.as_ref()) {
        paths.extend(
            index
                .paths()
                .filter(|path| is_delta_file(path))
                .map(PathBuf::from),
        );
    }
    for path in listed {
        let relative = path
            .strip_prefix(&old.root)
            .or_else(|_| path.strip_prefix(base))
            .unwrap_or(path);
        let inside = relative
            .components()
            .all(|component| matches!(component, Component::Normal(_)));
        if inside && is_delta_file(relative) {
            paths.push(relative.to_path_buf());
        }
    }
    sort_unique(&mut paths);
    paths
}

fn submodules(old: &Side, new: &Side) -> FxHashSet<PathBuf> {
    [old, new]
        .iter()
        .filter_map(|side| side.index.as_ref())
        .flat_map(|index| index.submodules().cloned())
        .collect()
}

/// The delta files a walk of each tree finds, in [`sort_unique`] order.
fn walked_paths(
    old: &Side,
    new: &Side,
    submodules: &FxHashSet<PathBuf>,
) -> io::Result<Vec<PathBuf>> {
    let (mut paths, found_new) = both(
        || walk::files(&old.root, old.git.as_ref(), submodules),
        || walk::files(&new.root, new.git.as_ref(), submodules),
    )?;
    paths.extend(found_new);
    sort_unique(&mut paths);
    Ok(paths)
}

/// The most threads one delta compares on.
const MAX_THREADS: usize = 8;

/// The number of threads that share the work. More than a few only add
/// scheduling cost to a task this short.
fn threads() -> usize {
    thread::available_parallelism().map_or(1, |cores| cores.get().min(MAX_THREADS))
}
