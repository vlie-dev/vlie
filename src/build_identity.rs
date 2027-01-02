// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Build identity selection when the Git command cannot supply a revision.

use std::path::{Path, PathBuf};

/// The explicitly supplied source revision, if it is nonempty.
pub fn stated_commit(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|commit| !commit.is_empty())
        .map(str::to_owned)
}

/// A source revision and the repository paths Cargo must watch to detect changes.
pub struct RepositoryRevision {
    /// Object ID of the checked out commit.
    pub commit: String,
    /// Existing files or directories whose change can move this revision.
    pub watch_paths: Vec<PathBuf>,
}

/// Locate a repository and resolve its current revision from ordinary Git files.
/// `git_dir` is the caller's explicit repository override, and `ceilings`
/// bound parent directory discovery. Linked worktrees share packed refs.
pub fn repository_revision(
    start: &Path,
    git_dir: Option<&Path>,
    ceilings: &[PathBuf],
) -> Option<RepositoryRevision> {
    let git_dir = find_git_dir(start, git_dir, ceilings)?;
    let common_dir = resolve_common_dir(&git_dir);
    let head_path = git_dir.join("HEAD");
    let head = std::fs::read_to_string(&head_path).ok()?;
    let head = head.trim();
    let mut watch_paths = Vec::new();
    let commit = if let Some(ref_name) = head.strip_prefix("ref:") {
        let ref_name = ref_name.trim();
        let commit = resolve_ref(&git_dir, &common_dir, ref_name)?;
        let ref_path = common_dir.join(ref_name);
        if let Some(existing) = ref_path.ancestors().find(|ancestor| ancestor.exists()) {
            watch_paths.push(existing.to_owned());
        }
        watch_paths.push(common_dir.join("packed-refs"));
        commit
    } else if is_commit_oid(head) {
        head.to_owned()
    } else {
        return None;
    };
    watch_paths.push(head_path);
    watch_paths.push(common_dir.join("reftable"));
    watch_paths.retain(|path| path.exists());
    Some(RepositoryRevision {
        commit,
        watch_paths,
    })
}

fn find_git_dir(start: &Path, git_dir: Option<&Path>, ceilings: &[PathBuf]) -> Option<PathBuf> {
    if let Some(path) = git_dir.filter(|path| !path.as_os_str().is_empty()) {
        return Some(start.join(path));
    }
    for dir in start.ancestors() {
        if ceilings.iter().any(|ceiling| ceiling == dir) {
            break;
        }
        let dot_git = dir.join(".git");
        if dot_git.is_dir() {
            return Some(dot_git);
        }
        if dot_git.is_file() {
            let content = std::fs::read_to_string(&dot_git).ok()?;
            let target = content.trim().strip_prefix("gitdir:")?.trim();
            if target.is_empty() {
                return None;
            }
            let path = PathBuf::from(target);
            return Some(if path.is_absolute() {
                path
            } else {
                dir.join(path)
            });
        }
    }
    None
}

fn resolve_common_dir(git_dir: &Path) -> PathBuf {
    let commondir_file = git_dir.join("commondir");
    let Ok(content) = std::fs::read_to_string(&commondir_file) else {
        return git_dir.to_path_buf();
    };
    let target = content.trim();
    if target.is_empty() {
        return git_dir.to_path_buf();
    }
    let path = PathBuf::from(target);
    if path.is_absolute() {
        path
    } else {
        git_dir.join(path)
    }
}

fn resolve_ref(git_dir: &Path, common_dir: &Path, ref_name: &str) -> Option<String> {
    for base in [git_dir, common_dir] {
        if let Ok(content) = std::fs::read_to_string(base.join(ref_name)) {
            let trimmed = content.trim();
            if is_commit_oid(trimmed) {
                return Some(trimmed.to_owned());
            }
        }
    }
    let packed = std::fs::read_to_string(common_dir.join("packed-refs")).ok()?;
    for line in packed.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('^') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(oid) = parts.next() else {
            continue;
        };
        let Some(name) = parts.next() else {
            continue;
        };
        if name == ref_name && is_commit_oid(oid) {
            return Some(oid.to_owned());
        }
    }
    None
}

fn is_commit_oid(value: &str) -> bool {
    (value.len() == 40 || value.len() == 64) && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// The Cargo profile's directory, such as `debug` or `dist`. `PROFILE` only
/// tells `debug` from `release`, so the name comes from the directory above
/// `build/` in `OUT_DIR`.
pub fn profile(out: &Path) -> Option<String> {
    let build = out
        .ancestors()
        .find(|path| path.file_name().is_some_and(|name| name == "build"))?;
    let profile = build.parent().and_then(Path::file_name)?;
    Some(profile.to_string_lossy().into_owned())
}
