// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use anyhow::Result;
use std::path::{Path, PathBuf};
use vlie_xtask_core::filesystem::copy_cow;
use vlie_xtask_core::worktree::{SeedOptions, parse_porcelain_worktrees, seed};

#[test]
fn copy_cow_clones_directory_tree() {
    let base = tempfile::tempdir().unwrap();
    let src = base.path().join("src");
    let dst = base.path().join("dst");
    std::fs::create_dir_all(src.join("deps")).unwrap();
    std::fs::write(src.join("deps/sample.rlib"), b"ok").unwrap();

    let mode = copy_cow(&src, &dst).unwrap();
    assert!(!mode.is_empty());
    assert_eq!(std::fs::read(dst.join("deps/sample.rlib")).unwrap(), b"ok");
}

/// A donor and a new worktree, whose sources are newer than the donor's
/// build.
struct Pair {
    base: tempfile::TempDir,
    args: SeedOptions,
}

impl Pair {
    fn new() -> Pair {
        let base = tempfile::tempdir().unwrap();
        let pair = Pair {
            args: SeedOptions {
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

/// Cargo rebuilds a crate whose sources are newer than its last build, so
/// a copy that looks newer than it is runs the donor's code.
#[test]
fn the_copy_is_as_old_as_the_donors_build() {
    let pair = Pair::new();
    let built = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    let path = pair.path("donor/target/debug/built");
    let file = std::fs::File::options().write(true).open(path).unwrap();
    file.set_modified(built).unwrap();
    let lock_path = pair.path("dest/target/debug/.cargo-lock");
    let existing_lock = std::fs::File::options()
        .read(true)
        .write(true)
        .open(&lock_path)
        .unwrap();
    pair.seed().unwrap();
    let copy = pair.path("dest/target/debug/built");
    let copied = copy.metadata().unwrap().modified().unwrap();
    assert_eq!(copied, file.metadata().unwrap().modified().unwrap());
    // A waiter that opened the old lock before the seed still excludes
    // a process opening the same lock path after replacement.
    existing_lock.lock().unwrap();
    let later = std::fs::File::options()
        .read(true)
        .write(true)
        .open(lock_path)
        .unwrap();
    assert!(matches!(
        later.try_lock(),
        Err(std::fs::TryLockError::WouldBlock)
    ));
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

#[test]
fn worktree_porcelain_preserves_spaces_and_ignores_metadata() {
    let sample = "worktree /repo/with spaces\r\nHEAD 123\r\nlocked temporarily\r\n\r\nworktree /repo/second\r\ndetached\r\n";
    assert_eq!(
        parse_porcelain_worktrees(sample),
        [
            PathBuf::from("/repo/with spaces"),
            PathBuf::from("/repo/second")
        ]
    );
    assert!(parse_porcelain_worktrees("HEAD 123\nprunable\n").is_empty());
}

#[test]
fn seed_checks_the_resolved_target_instead_of_lexical_ancestors() {
    use vlie_xtask_core::filesystem::OsFiles;
    use vlie_xtask_core::worktree::SeedPlan;

    let pair = Pair::new();
    // This spelling passes through the donor profile, but resolves to the sibling.
    let destination = pair.path("donor/target/debug/../../../dest");
    let plan = SeedPlan::resolve(&OsFiles, &pair.path("donor"), &destination, &pair.args).unwrap();
    assert_eq!(
        plan.destination().canonicalize().unwrap(),
        pair.path("dest/target/debug").canonicalize().unwrap()
    );
}

#[test]
fn a_relative_target_in_the_donor_working_directory_is_refused() {
    use std::process::Command;
    use vlie_xtask_core::filesystem::OsFiles;
    use vlie_xtask_core::worktree::SeedPlan;

    const CHILD: &str = "VLIE_TEST_SEED_RELATIVE_DONOR";
    if let Some(donor) = std::env::var_os(CHILD) {
        let options = SeedOptions {
            profile: "debug".to_owned(),
            force: false,
            wait: false,
        };
        let error = SeedPlan::resolve(&OsFiles, Path::new(&donor), Path::new(""), &options)
            .err()
            .unwrap();
        assert!(error.to_string().contains("staging directory"));
        assert!(!Path::new("target").exists());
        return;
    }
    let pair = Pair::new();
    let result = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "worktree_api::a_relative_target_in_the_donor_working_directory_is_refused",
        ])
        .env(CHILD, pair.path("donor"))
        .current_dir(pair.path("donor/target/debug"))
        .output()
        .unwrap();
    assert!(
        result.status.success() && String::from_utf8_lossy(&result.stdout).contains("1 passed"),
        "{result:?}"
    );
}
