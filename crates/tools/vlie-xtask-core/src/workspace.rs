// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which checkout an `xtask` run works on (ADR-0874), and the locks and the
//! Git calls that several of its commands share.
//!
//! Walking up from the current working directory instead of baking
//! `env!("CARGO_MANIFEST_DIR")` ensures an `xtask` binary seeded from another
//! git worktree via copy-on-write (`cargo xtask worktree-seed`) always operates
//! on the caller's worktree rather than the donor worktree.

use std::ffi::OsStr;
use std::fs::{File, TryLockError};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};

/// Locate the Vlie workspace root for the active checkout.
///
/// Walks upward from [`std::env::current_dir`], then from the running
/// executable, whose `target/` belongs to the worktree it was seeded into.
/// `CARGO_MANIFEST_DIR` is the last resort, for an executable copied out of
/// the checkout and started elsewhere.
pub fn workspace_root() -> Result<PathBuf> {
    for start in [std::env::current_dir(), std::env::current_exe()] {
        if let Ok(start) = start
            && let Some(root) = find_workspace_root(&start)
        {
            return Ok(root);
        }
    }
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()
        .context("locating workspace root from CARGO_MANIFEST_DIR")
}

/// The nearest directory above `start` that holds this crate, or without one
/// the nearest whose `Cargo.toml` declares a `[workspace]` table. `fuzz/` and
/// `editors/zed/` are workspaces of their own inside the checkout, so the
/// table alone doesn't name the root.
pub fn find_workspace_root(start: &Path) -> Option<PathBuf> {
    let checkout = start
        .ancestors()
        .find(|dir| dir.join("crates/tools/vlie-xtask/Cargo.toml").is_file());
    let workspace = || {
        start.ancestors().find(|dir| {
            std::fs::read_to_string(dir.join("Cargo.toml"))
                .is_ok_and(|text| text.lines().any(|line| line.trim() == "[workspace]"))
        })
    };
    checkout.or_else(workspace).map(Path::to_path_buf)
}

/// Cargo's lock files in `profile`, a `target/<profile>/` directory, held so
/// that no build starts in it. `None` when a build holds one, unless `wait`
/// is set. Empty when Cargo never built there.
pub fn lock_profile(profile: &Path, wait: bool) -> Result<Option<Vec<File>>> {
    let mut held = Vec::new();
    for name in [".cargo-lock", ".cargo-build-lock"] {
        let path = profile.join(name);
        let file = match File::options().read(true).write(true).open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(error).with_context(|| format!("opening {}", path.display()));
            }
        };
        if wait {
            file.lock()
                .with_context(|| format!("waiting for {}", path.display()))?;
        } else {
            match file.try_lock() {
                Ok(()) => {}
                Err(TryLockError::WouldBlock) => return Ok(None),
                Err(TryLockError::Error(error)) => {
                    return Err(error).with_context(|| format!("locking {}", path.display()));
                }
            }
        }
        held.push(file);
    }
    Ok(Some(held))
}

/// What `git` prints when run in `cwd`. Its messages go to standard error.
pub fn git<I, S>(cwd: &Path, args: I) -> Result<Vec<u8>>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let output = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .stderr(Stdio::inherit())
        .output()
        .context("running git")?;
    if !output.status.success() {
        bail!("git failed: {}", output.status);
    }
    Ok(output.stdout)
}

/// `text` with each line ended by a single `\n`, as every host reads it.
pub fn universal_newlines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn finds_nearest_workspace_manifest_upward() {
        let base = tempfile::tempdir().unwrap();
        let nested = base.path().join("crates/sub/src");
        std::fs::create_dir_all(&nested).unwrap();
        write(
            &base.path().join("Cargo.toml"),
            "[workspace]\nmembers = []\n",
        );
        write(
            &base.path().join("crates/sub/Cargo.toml"),
            "[package]\nname = \"sub\"\n",
        );

        assert_eq!(find_workspace_root(&nested).as_deref(), Some(base.path()));
    }

    /// `fuzz/` and `editors/zed/` declare a workspace of their own.
    #[test]
    fn a_nested_workspace_of_the_checkout_is_not_its_root() {
        let checkout = tempfile::tempdir().unwrap();
        for manifest in ["Cargo.toml", "fuzz/Cargo.toml"] {
            write(&checkout.path().join(manifest), "[workspace]\n");
        }
        write(
            &checkout.path().join("crates/tools/vlie-xtask/Cargo.toml"),
            "[package]\n",
        );
        let fuzz = checkout.path().join("fuzz");
        assert_eq!(find_workspace_root(&fuzz).as_deref(), Some(checkout.path()));
    }

    #[test]
    fn a_profile_a_build_holds_is_not_locked() {
        let profile = tempfile::tempdir().unwrap();
        let held = File::create(profile.path().join(".cargo-lock")).unwrap();
        held.lock().unwrap();
        assert!(lock_profile(profile.path(), false).unwrap().is_none());
        held.unlock().unwrap();
        let locks = lock_profile(profile.path(), false).unwrap();
        assert_eq!(locks.map(|locks| locks.len()), Some(1));
    }
}
