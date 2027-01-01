// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask worktree-seed`: clone a donor worktree's `target/<profile>`
//! into the active worktree using filesystem copy-on-write (APFS `cp -c` on
//! macOS, `cp --reflink=auto` on Linux, with a plain recursive copy fallback).
//!
//! Seeding a new agent worktree with copy-on-write gives it a warm Cargo build
//! cache in about a second with near-zero initial disk allocation, eliminating
//! both cold multi-minute compiles of the dependencies and the `56 GiB * N`
//! disk explosion across parallel agent worktrees. The copy keeps every
//! file's modification time, because Cargo compares them with the sources':
//! a crate whose sources are newer than the donor's build is compiled again.

use std::path::{Component, Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use clap::Args;

use std::io::Write as _;

use crate::workspace::{lock_profile, workspace_root};

/// Arguments for `cargo xtask worktree-seed`.
#[derive(Args)]
pub struct WorktreeSeedArgs {
    /// Path to the donor worktree whose `target/<profile>` is cloned.
    /// Defaults to the first other git worktree of this repository that has
    /// one.
    #[arg(long)]
    from: Option<PathBuf>,
    /// Cargo profile directory under `target/` to seed.
    #[arg(long, default_value = "debug")]
    profile: String,
    /// Overwrite an existing `target/<profile>` in the current worktree.
    #[arg(long)]
    force: bool,
    /// Wait for a running build of either worktree instead of failing.
    #[arg(long)]
    wait: bool,
}

/// Seeds this worktree's `target/<profile>` directory from a sibling worktree.
pub fn run(args: &WorktreeSeedArgs) -> Result<()> {
    let dest_root = workspace_root()?;
    let donor_root = match &args.from {
        Some(path) => path
            .canonicalize()
            .with_context(|| format!("resolving donor path {}", path.display()))?,
        None => discover_donor_worktree(&dest_root, &args.profile)?,
    };
    seed(&donor_root, &dest_root, args)
}

/// Clone `target/<profile>` of `donor_root` into `dest_root`.
///
/// Everything that can refuse the clone, and the clone itself, comes before
/// the worktree loses the build directory it has.
fn seed(donor_root: &Path, dest_root: &Path, args: &WorktreeSeedArgs) -> Result<()> {
    let profile = Path::new(&args.profile);
    let mut parts = profile.components();
    if profile.as_os_str().is_empty() || !parts.all(|part| matches!(part, Component::Normal(_))) {
        bail!(
            "--profile takes a directory under target/, such as `debug`, not `{}`",
            args.profile
        );
    }

    let donor_profile = donor_root.join("target").join(profile);
    let donor_profile = donor_profile
        .canonicalize()
        .with_context(|| format!("finding the donor's {}", donor_profile.display()))?;
    let dest_target = dest_root.join("target");
    let dest_profile = dest_target.join(profile);
    if dest_profile
        .canonicalize()
        .is_ok_and(|own| own == donor_profile)
    {
        bail!(
            "the current worktree builds in {} itself; pass --from <other-worktree>",
            donor_profile.display()
        );
    }
    let replaces = dest_profile.exists();
    if replaces && !args.force {
        bail!(
            "{} already exists; pass --force to replace it",
            dest_profile.display()
        );
    }

    // A donor's build in progress would be copied half-written, and one of
    // this worktree would lose its files. Every seed locks in the order of the
    // paths, or two in opposite directions would wait for each other.
    let mut locks = Vec::new();
    let mut builds = vec![donor_profile.clone()];
    if replaces {
        let own = dest_profile.canonicalize();
        builds.push(own.with_context(|| format!("finding {}", dest_profile.display()))?);
    }
    builds.sort();
    for built in &builds {
        let Some(held) = lock_profile(built, args.wait)? else {
            bail!(
                "a build holds {}; rerun with --wait or once it finishes",
                built.display()
            );
        };
        locks.extend(held);
    }

    let started = std::time::Instant::now();
    std::fs::create_dir_all(&dest_target)
        .with_context(|| format!("creating {}", dest_target.display()))?;
    let staging = tempfile::Builder::new()
        .prefix(".seed-")
        .tempdir_in(&dest_target)
        .with_context(|| format!("creating a directory in {}", dest_target.display()))?;
    let copy = staging.path().join("profile");
    let mode = copy_cow(&donor_profile, &copy)?;
    if replaces {
        std::fs::remove_dir_all(&dest_profile)
            .with_context(|| format!("removing existing {}", dest_profile.display()))?;
    }
    if let Some(parent) = dest_profile.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    std::fs::rename(&copy, &dest_profile)
        .with_context(|| format!("moving the copy to {}", dest_profile.display()))?;

    let _ = writeln!(
        std::io::stdout(),
        "Seeded {} from {} in {:.2}s ({mode}).",
        dest_profile.display(),
        donor_profile.display(),
        started.elapsed().as_secs_f64()
    );
    Ok(())
}

/// Find the first sibling git worktree other than `current` that has a
/// populated `target/<profile>` directory.
fn discover_donor_worktree(current: &Path, profile: &str) -> Result<PathBuf> {
    let output = Command::new("git")
        .args(["worktree", "list", "--porcelain"])
        .current_dir(current)
        .output()
        .context("running `git worktree list --porcelain`")?;
    if !output.status.success() {
        bail!(
            "`git worktree list --porcelain` failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let current_canon = current
        .canonicalize()
        .unwrap_or_else(|_| current.to_path_buf());
    for candidate in parse_porcelain_worktrees(&stdout) {
        let canon = candidate.canonicalize().unwrap_or(candidate);
        if canon != current_canon && canon.join("target").join(profile).is_dir() {
            return Ok(canon);
        }
    }
    bail!("no sibling git worktree holds target/{profile}; pass --from <worktree> explicitly");
}

/// Parse `worktree <path>` lines from `git worktree list --porcelain`.
fn parse_porcelain_worktrees(porcelain: &str) -> Vec<PathBuf> {
    porcelain
        .lines()
        .filter_map(|line| line.strip_prefix("worktree "))
        .map(PathBuf::from)
        .collect()
}

/// Copy the directory `src` to `dst`, which doesn't exist, with the
/// modification times of its files.
fn copy_cow(src: &Path, dst: &Path) -> Result<&'static str> {
    let mut cmd = Command::new("cp");
    if cfg!(target_os = "macos") {
        cmd.arg("-cRp");
    } else {
        cmd.args(["--reflink=auto", "-Rp"]);
    }
    let status = cmd
        .arg(src)
        .arg(dst)
        .status()
        .with_context(|| format!("cloning {} -> {}", src.display(), dst.display()))?;
    if status.success() {
        return Ok("copy-on-write");
    }

    // Fall back gracefully when the underlying filesystem or `cp` binary does
    // not support reflinks or APFS clones (for example cross-mount Docker
    // bind mounts or non-GNU `cp`).
    if dst.exists() {
        let _ = std::fs::remove_dir_all(dst);
    }
    let fallback = Command::new("cp")
        .arg("-Rp")
        .arg(src)
        .arg(dst)
        .status()
        .with_context(|| format!("copying {} -> {}", src.display(), dst.display()))?;
    if !fallback.success() {
        bail!(
            "copy of {} -> {} failed with {fallback} (after copy-on-write exited with {status})",
            src.display(),
            dst.display()
        );
    }
    Ok("plain copy fallback")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_cow_clones_directory_tree() {
        let base = std::env::temp_dir().join(format!("vlie-worktree-seed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let src = base.join("src");
        let dst = base.join("dst");
        std::fs::create_dir_all(src.join("deps")).unwrap();
        std::fs::write(src.join("deps/sample.rlib"), b"ok").unwrap();

        let mode = copy_cow(&src, &dst).unwrap();
        assert!(!mode.is_empty());
        assert_eq!(std::fs::read(dst.join("deps/sample.rlib")).unwrap(), b"ok");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// A donor and a new worktree, whose sources are newer than the donor's
    /// build.
    struct Pair {
        base: tempfile::TempDir,
        args: WorktreeSeedArgs,
    }

    impl Pair {
        fn new() -> Pair {
            let base = tempfile::tempdir().unwrap();
            let pair = Pair {
                args: WorktreeSeedArgs {
                    from: None,
                    profile: "debug".to_owned(),
                    force: true,
                    wait: false,
                },
                base,
            };
            write(&pair.path("donor/target/debug/.cargo-lock"), "");
            write(&pair.path("donor/target/debug/built"), "donor");
            write(&pair.path("dest/target/debug/.cargo-lock"), "");
            write(&pair.path("dest/target/debug/built"), "dest");
            pair
        }

        fn path(&self, path: &str) -> PathBuf {
            self.base.path().join(path)
        }

        fn seed(&self) -> Result<()> {
            seed(&self.path("donor"), &self.path("dest"), &self.args)
        }

        /// What the build directory of the worktree `name` holds, and nothing
        /// when it is gone.
        fn built(&self, name: &str) -> String {
            let path = self.path(name).join("target/debug/built");
            std::fs::read_to_string(path).unwrap_or_default()
        }
    }

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn an_existing_build_is_replaced_only_by_force() {
        let mut pair = Pair::new();
        pair.args.force = false;
        assert!(pair.seed().is_err());
        assert_eq!(pair.built("dest"), "dest");
        pair.args.force = true;
        pair.seed().unwrap();
        assert_eq!(pair.built("dest"), "donor");
        assert_eq!(pair.built("donor"), "donor");
    }

    /// Cargo rebuilds a crate whose sources are newer than its last build, so
    /// a copy that looks newer than it is runs the donor's code.
    #[test]
    fn the_copy_is_as_old_as_the_donors_build() {
        let pair = Pair::new();
        let built = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        let path = pair.path("donor/target/debug/built");
        let file = std::fs::File::options().write(true).open(path).unwrap();
        file.set_modified(built).unwrap();
        pair.seed().unwrap();
        let copy = pair.path("dest/target/debug/built");
        let copied = copy.metadata().unwrap().modified().unwrap();
        assert_eq!(copied, file.metadata().unwrap().modified().unwrap());
    }

    #[test]
    fn a_running_build_keeps_the_worktrees_own_cache() {
        for building in ["donor", "dest"] {
            let pair = Pair::new();
            let lock = pair.path(building).join("target/debug/.cargo-lock");
            let lock = std::fs::File::open(lock).unwrap();
            lock.lock_shared().unwrap();
            assert!(pair.seed().is_err(), "{building}");
            assert_eq!(pair.built("dest"), "dest", "{building}");
        }
    }

    /// Two seeds in opposite directions would each hold what the other waits
    /// for if each locked its own donor first.
    #[test]
    fn a_waiting_seed_locks_the_builds_in_one_order() {
        let locks = |pair: &Pair| {
            ["dest", "donor"].map(|name| {
                let lock = pair.path(name).join("target/debug/.cargo-lock");
                std::fs::File::open(lock).unwrap()
            })
        };
        for reversed in [false, true] {
            let mut pair = Pair::new();
            pair.args.wait = true;
            let [first, second] = locks(&pair);
            second.lock_shared().unwrap();
            std::thread::scope(|scope| {
                let pair = &pair;
                let seeding = scope.spawn(move || {
                    let (from, to) = if reversed {
                        ("dest", "donor")
                    } else {
                        ("donor", "dest")
                    };
                    seed(&pair.path(from), &pair.path(to), &pair.args)
                });
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
                let mut ordered = false;
                while !ordered && std::time::Instant::now() < deadline {
                    ordered = first.try_lock_shared().is_err();
                    if !ordered {
                        first.unlock().unwrap();
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                }
                second.unlock().unwrap();
                seeding.join().unwrap().unwrap();
                assert!(ordered, "reversed: {reversed}");
            });
        }
    }

    #[test]
    fn a_profile_outside_target_is_refused() {
        for outside in ["", ".", "..", "../sources", "debug/../../sources"] {
            let mut pair = Pair::new();
            write(&pair.path("donor/sources/lib.rs"), "donor");
            write(&pair.path("dest/sources/lib.rs"), "dest");
            pair.args.profile = outside.to_owned();
            assert!(pair.seed().is_err(), "`{outside}`");
            let kept = std::fs::read_to_string(pair.path("dest/sources/lib.rs"));
            assert_eq!(kept.unwrap(), "dest", "`{outside}`");
            assert_eq!(pair.built("dest"), "dest", "`{outside}`");
        }
        let mut pair = Pair::new();
        pair.args.profile = pair.path("dest").to_string_lossy().into_owned();
        assert!(pair.seed().is_err());
        assert_eq!(pair.built("dest"), "dest");
    }

    /// Two worktrees can share one `target/` through a symbolic link.
    #[cfg(unix)]
    #[test]
    fn a_target_shared_with_the_donor_is_kept() {
        let pair = Pair::new();
        let own = pair.path("dest/target");
        std::fs::rename(&own, pair.path("dest/unused")).unwrap();
        std::os::unix::fs::symlink(pair.path("donor/target"), own).unwrap();
        assert!(pair.seed().is_err());
        assert_eq!(pair.built("donor"), "donor");
    }

    #[test]
    fn parses_git_worktree_porcelain_paths() {
        let sample = "\
worktree /repo/vlie
HEAD b51202dd5
branch refs/heads/main

worktree /repo/vlie-agent-1
HEAD b51202dd5
branch refs/heads/feat/x
";
        assert_eq!(
            parse_porcelain_worktrees(sample),
            vec![
                PathBuf::from("/repo/vlie"),
                PathBuf::from("/repo/vlie-agent-1")
            ]
        );
    }
}
