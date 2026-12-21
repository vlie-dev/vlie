// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Runtime workspace-root discovery for `vlie-xtask` (ADR-0874).
//!
//! Walking up from the current working directory instead of baking
//! `env!("CARGO_MANIFEST_DIR")` ensures an `xtask` binary seeded from another
//! git worktree via copy-on-write (`cargo xtask worktree-seed`) always operates
//! on the caller's worktree rather than the donor worktree.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

/// Locate the Vlie workspace root for the active checkout.
///
/// Prefers walking upward from [`std::env::current_dir`] to the nearest
/// `Cargo.toml` declaring `[workspace]`, falling back to `CARGO_MANIFEST_DIR`
/// only when invoked from outside a workspace tree.
pub(crate) fn workspace_root() -> Result<PathBuf> {
    if let Ok(cwd) = std::env::current_dir()
        && let Some(root) = find_workspace_root(&cwd)
    {
        return Ok(root);
    }
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .context("locating workspace root from CARGO_MANIFEST_DIR")
}

/// Walk upward from `start` to the nearest directory whose `Cargo.toml`
/// declares a `[workspace]` table.
pub(crate) fn find_workspace_root(start: &Path) -> Option<PathBuf> {
    for dir in start.ancestors() {
        let manifest = dir.join("Cargo.toml");
        if manifest.is_file()
            && let Ok(text) = std::fs::read_to_string(&manifest)
            && text.lines().any(|line| line.trim() == "[workspace]")
        {
            return Some(dir.to_path_buf());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_nearest_workspace_manifest_upward() {
        let base = std::env::temp_dir().join(format!("vlie-ws-root-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let nested = base.join("crates/sub/src");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(base.join("Cargo.toml"), "[workspace]\nmembers = []\n").unwrap();
        std::fs::write(
            base.join("crates/sub/Cargo.toml"),
            "[package]\nname = \"sub\"\n",
        )
        .unwrap();

        assert_eq!(find_workspace_root(&nested), Some(base.clone()));
        let _ = std::fs::remove_dir_all(&base);
    }
}
