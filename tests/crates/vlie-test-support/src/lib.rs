// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared test setup, isolated settings, executable fixtures, optional
//! prerequisite reporting, and Gradle store seeding.
//!
//! What the tests of several crates share: a configuration root of its own
//! for each test process, writing a program that a test then runs, and seeding
//! a Gradle user home of a test's own.
//!
//! An executable that links this crate gets a new empty `XDG_CONFIG_HOME`
//! before `main` runs, so no test reads the developer's settings. Every test
//! target of the workspace links it, and no program that ships does.
//!
//! Tests run on threads of one process, and a process that one of them
//! starts holds a copy of every open file until it runs its own program. On
//! Unix a file that any process holds open for writing can't run (`Text file
//! busy`), so here a child process does the writing and the test process
//! never opens the file.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A written program runs while other threads start processes | concurrency or cancellation | — | `tests/it/programs.rs::a_written_program_runs_while_other_threads_start_processes` |
//! | Writing and copying don't depend on the caller's `PATH` | unit | — | `tests/it/programs.rs::a_program_is_written_and_copied_with_an_empty_path` |
//! | A copied program replaces one that is still open for writing | concurrency or cancellation | — | `tests/it/programs.rs::a_copy_replaces_a_file_still_open_for_writing` |
//! | Seeding a Gradle home copies read-only store files as writable without mutating the store | unit | — | `tests::seeding_copies_read_only_store_as_writable_and_preserves_existing_home` |
//! | A store variable that names no directory fails instead of leaving the home unseeded | error path that no source file can reach | — | `tests::a_variable_that_names_no_directory_fails_and_an_unset_one_seeds_nothing` |
//! | A seeding that fails, as on a link in the store, leaves no home and no copy behind | error path that no source file can reach | — | `tests::a_failed_seed_leaves_no_home_behind` |
//! | A caller that finds a home another thread seeds finds all of it | concurrency or cancellation | — | `tests::concurrent_seeds_of_one_home_each_return_a_complete_home` |
//! | Each test process has an empty configuration root of its own, whatever root its caller has, and removes it at its end | configuration | — | `tests/it/config_home.rs::a_test_process_leaves_the_configuration_root_of_its_caller` |
//! | A test may give its own executable a configuration root | configuration | — | `tests/it/config_home.rs::a_test_run_again_by_a_test_keeps_the_root_it_is_given` |
//! | Tools that mise manages keep their versions when the root changes | configuration | — | `config_home::tests::mise_keeps_the_configuration_the_caller_had` |

mod config_home;
#[cfg(feature = "prerequisites")]
mod prerequisites;

#[cfg(feature = "prerequisites")]
pub use prerequisites::lacks;

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

pub use config_home::TEST_CONFIG_HOME_ENV;

/// The home of an installed JDK of version `feature`, for a test: the one
/// `VLIE_TEST_JDK_<feature>` names, else one beside `JAVA_HOME`.
pub fn installed_jdk(
    feature: u32,
    feature_version: impl Fn(&Path) -> Option<u32>,
) -> Option<PathBuf> {
    let named = std::env::var_os(format!("VLIE_TEST_JDK_{feature}")).map(PathBuf::from);
    let beside = std::env::var_os("JAVA_HOME")
        .and_then(|home| std::fs::read_dir(Path::new(&home).parent()?).ok())
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()));
    named
        .into_iter()
        .chain(beside)
        .find(|home| feature_version(home) == Some(feature))
        .and_then(|home| home.canonicalize().ok())
}

/// The variable that names a prepared, read-only Gradle store, whose derived
/// caches seed each test's own `GRADLE_USER_HOME`.
const STORE_VAR: &str = "VLIE_TEST_GRADLE_STORE";

/// Seed `dest` from the prepared read-only store that the variable
/// `VLIE_TEST_GRADLE_STORE` names, when it is set and `dest` does not exist
/// yet.
///
/// # Errors
///
/// Fails when the variable names no directory, and where
/// [`seed_gradle_user_home_from`] does.
pub fn seed_gradle_user_home(dest: &Path) -> io::Result<()> {
    seed_from_named_store(std::env::var_os(STORE_VAR), dest)
}

/// [`seed_gradle_user_home`] with the value of its variable.
fn seed_from_named_store(store: Option<OsString>, dest: &Path) -> io::Result<()> {
    let Some(store) = store else {
        return Ok(());
    };
    let store = PathBuf::from(store);
    if !store.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!(
                "{STORE_VAR} names {}, which is not a directory: prepare it with \
                 `cargo xtask gradle-test-store`, or unset the variable",
                store.display()
            ),
        ));
    }
    seed_gradle_user_home_from(&store, dest)
}

/// Seed `dest` from the prepared read-only Gradle store at `store` when
/// `dest` does not exist yet. Every copied file and directory is made
/// owner-writable so Gradle can lock and extend its own home without touching
/// `store`.
///
/// `dest` appears only once it is complete, so a caller that finds it, on
/// another thread or after a failure, finds all of it.
///
/// # Errors
///
/// Fails, and leaves no `dest`, when `store` cannot be read or holds an entry
/// that is neither a file nor a directory, or when `dest` cannot be written.
pub fn seed_gradle_user_home_from(store: &Path, dest: &Path) -> io::Result<()> {
    static SEEDS: AtomicUsize = AtomicUsize::new(0);

    if dest.try_exists().map_err(|e| at(dest, &e))? {
        return Ok(());
    }
    let mut name = dest
        .file_name()
        .ok_or_else(|| io::Error::other(format!("{} names no directory", dest.display())))?
        .to_os_string();
    name.push(format!(
        ".seeding-{}-{}",
        std::process::id(),
        SEEDS.fetch_add(1, Ordering::Relaxed)
    ));
    let staging = dest.with_file_name(name);
    let seeded = copy_store(store, &staging).and_then(|()| publish(&staging, dest));
    if seeded.is_err() {
        // The seeding's own error is the one to report.
        let _ = fs::remove_dir_all(&staging);
    }
    seeded
}

/// Copy the tree at `store` to the new directory `staging`.
fn copy_store(store: &Path, staging: &Path) -> io::Result<()> {
    let mut stack = vec![(store.to_path_buf(), staging.to_path_buf())];
    while let Some((src_dir, dst_dir)) = stack.pop() {
        fs::create_dir_all(&dst_dir).map_err(|e| at(&dst_dir, &e))?;
        for entry in fs::read_dir(&src_dir).map_err(|e| at(&src_dir, &e))? {
            let entry = entry.map_err(|e| at(&src_dir, &e))?;
            let src_path = entry.path();
            let file_type = entry.file_type().map_err(|e| at(&src_path, &e))?;
            let dst_path = dst_dir.join(entry.file_name());
            if file_type.is_dir() {
                stack.push((src_path, dst_path));
            } else if file_type.is_file() {
                fs::copy(&src_path, &dst_path).map_err(|e| at(&src_path, &e))?;
                make_owner_writable(&dst_path).map_err(|e| at(&dst_path, &e))?;
            } else {
                return Err(io::Error::other(format!(
                    "{} is neither a file nor a directory, and a seeded home would lack it",
                    src_path.display()
                )));
            }
        }
    }
    Ok(())
}

/// Give the complete home at `staging` its name `dest`, or remove it when
/// another caller has published one meanwhile.
fn publish(staging: &Path, dest: &Path) -> io::Result<()> {
    match fs::rename(staging, dest) {
        Err(_) if dest.is_dir() => fs::remove_dir_all(staging).map_err(|e| at(staging, &e)),
        renamed => renamed.map_err(|e| at(dest, &e)),
    }
}

/// `error` with the path it is about.
fn at(path: &Path, error: &io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("{}: {error}", path.display()))
}

#[cfg(unix)]
fn make_owner_writable(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let mut permissions = fs::metadata(path)?.permissions();
    permissions.set_mode(permissions.mode() | 0o200);
    fs::set_permissions(path, permissions)
}

#[cfg(not(unix))]
fn make_owner_writable(path: &Path) -> io::Result<()> {
    let mut permissions = fs::metadata(path)?.permissions();
    permissions.set_readonly(false);
    fs::set_permissions(path, permissions)
}

/// Write `content` to a new file at `path`, replacing any file there, and
/// make it executable. The directory of `path` must exist.
///
/// # Errors
///
/// Fails when the file can't be written.
pub fn write_executable(path: impl AsRef<Path>, content: impl AsRef<[u8]>) -> io::Result<()> {
    imp::write(path.as_ref(), content.as_ref())
}

/// Copy the program at `from` to a new file at `to`, replacing any file
/// there, and make it executable.
///
/// # Errors
///
/// Fails when the file can't be copied.
pub fn copy_executable(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
    imp::copy(from.as_ref(), to.as_ref())
}

#[cfg(unix)]
mod imp {
    use std::io::{self, Write};
    use std::path::{Path, PathBuf};
    use std::process::{Command, ExitStatus, Stdio};

    /// `path` as a command operand that no program reads as an option.
    fn operand(path: &Path) -> PathBuf {
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            Path::new(".").join(path)
        }
    }

    // Each script removes the old file first: a thread that wrote it in this
    // process may have left a copy of its descriptor in another child, and
    // that descriptor names the old file, not the new one.
    //
    // A test may narrow its own `PATH`, so `command -p` finds the tools on
    // the system's default one.

    pub(super) fn write(path: &Path, content: &[u8]) -> io::Result<()> {
        let mut writer = Command::new("/bin/sh")
            .args([
                "-c",
                r#"command -p rm -f "$1" && command -p cat > "$1" && command -p chmod 755 "$1""#,
                "sh",
            ])
            .arg(operand(path))
            .stdin(Stdio::piped())
            .spawn()?;
        // The pipe closes at the end of this statement, which ends `cat`.
        let written = writer
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("the writer has no stdin"))
            .and_then(|mut input| input.write_all(content));
        check(writer.wait()?, path)?;
        written
    }

    pub(super) fn copy(from: &Path, to: &Path) -> io::Result<()> {
        let status = Command::new("/bin/sh")
            .args([
                "-c",
                r#"command -p rm -f "$2" && command -p cp "$1" "$2" && command -p chmod 755 "$2""#,
                "sh",
            ])
            .args([operand(from), operand(to)])
            .status()?;
        check(status, to)
    }

    fn check(status: ExitStatus, path: &Path) -> io::Result<()> {
        if status.success() {
            Ok(())
        } else {
            Err(io::Error::other(format!(
                "writing {}: {status}",
                path.display()
            )))
        }
    }
}

#[cfg(not(unix))]
mod imp {
    use std::io;
    use std::path::Path;

    pub(super) fn write(path: &Path, content: &[u8]) -> io::Result<()> {
        std::fs::write(path, content)
    }

    pub(super) fn copy(from: &Path, to: &Path) -> io::Result<()> {
        std::fs::copy(from, to).map(drop)
    }
}

/// Isolate a scratch package's Cargo build or coverage measurement from
/// the instrumented build that runs the test. The scratch package is not
/// part of the outer product's coverage.
pub fn isolate_cargo_environment(command: &mut std::process::Command, target: &Path) {
    let coverage_vars: Vec<_> = std::env::vars_os()
        .map(|(name, _)| name)
        .chain(command.get_envs().map(|(name, _)| name.to_owned()))
        .filter(|name| name.to_string_lossy().starts_with("CARGO_LLVM_COV"))
        .collect();
    for name in coverage_vars {
        command.env_remove(name);
    }
    for name in [
        "LLVM_PROFILE_FILE",
        "RUSTFLAGS",
        "CARGO_ENCODED_RUSTFLAGS",
        "RUSTDOCFLAGS",
        "CARGO_ENCODED_RUSTDOCFLAGS",
        "CARGO_BUILD_RUSTFLAGS",
        "CARGO_BUILD_RUSTDOCFLAGS",
        "CARGO_BUILD_BUILD_DIR",
        "CARGO_BUILD_TARGET_DIR",
        "RUSTC_WRAPPER",
        "RUSTC_WORKSPACE_WRAPPER",
    ] {
        command.env_remove(name);
    }
    command.env("CARGO_TARGET_DIR", target);
}

/// Locate a workspace binary `bin` from package `pkg` for integration test
/// crates living under `tests/crates/`.
///
/// Honors `NEXTEST_BIN_EXE_<bin>` and `CARGO_BIN_EXE_<bin>` when set (for
/// example during `cargo-nextest` archive replay), and otherwise resolves
/// `<target>/<profile>/<bin>` beside the running test executable. When no
/// exact executable was supplied, Cargo verifies freshness before that
/// process uses the binary. The exact CI build marks its executables
/// explicitly, since dependencies of the test package have no
/// `NEXTEST_BIN_EXE` variable of their own.
pub fn workspace_bin(pkg: &str, bin: &str) -> PathBuf {
    let nextest_var = format!("NEXTEST_BIN_EXE_{bin}");
    let cargo_var = format!("CARGO_BIN_EXE_{bin}");
    if let Some(path) = std::env::var_os(&nextest_var).or_else(|| std::env::var_os(&cargo_var)) {
        return PathBuf::from(path);
    }
    let exe = std::env::current_exe().expect("test executable path");
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .expect("workspace root");
    // Walk up from the test executable to locate the Cargo profile directory
    // (`debug`, `release`, `debugging`, `dist`), handling both `deps/` and
    // Cargo 1.100 `build-dir/.../out/` layouts.
    let profile_dir = exe
        .ancestors()
        .skip(1)
        .find(|dir| {
            dir.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| matches!(n, "debug" | "release" | "debugging" | "dist"))
        })
        .map(Path::to_path_buf);
    if std::env::var_os("VLIE_TEST_EXACT_BUILD").is_some() {
        let profile_dir =
            profile_dir.expect("the exact test executable has no Cargo profile directory");
        return exact_workspace_binary(&profile_dir, bin);
    }
    let profile_dir = profile_dir.unwrap_or_else(|| workspace.join("target").join("debug"));
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| OsString::from("cargo"));
    verified_workspace_binary(&cargo, workspace, &profile_dir, pkg, bin)
}

/// An exact build contains the declared external executables next to its
/// test binaries. A missing executable fails without invoking Cargo.
fn exact_workspace_binary(profile_dir: &Path, bin: &str) -> PathBuf {
    let path = profile_dir.join(format!("{bin}{}", std::env::consts::EXE_SUFFIX));
    assert!(
        path.is_file(),
        "the exact test build has no executable at {}",
        path.display()
    );
    path
}

/// Cargo owns fingerprint checking for local test executables. Exact CI
/// executables bypass this fallback through their environment variables.
fn verified_workspace_binary(
    cargo: &std::ffi::OsStr,
    workspace: &Path,
    profile_dir: &Path,
    pkg: &str,
    bin: &str,
) -> PathBuf {
    use std::collections::BTreeSet;
    use std::sync::OnceLock;

    use parking_lot::Mutex;

    // A cached executable can predate the sources even when its file format
    // is correct. Let Cargo decide freshness once per executable and process.
    static VERIFIED: OnceLock<Mutex<BTreeSet<(PathBuf, String, String)>>> = OnceLock::new();
    let mut verified = VERIFIED.get_or_init(|| Mutex::new(BTreeSet::new())).lock();
    let key = (profile_dir.to_path_buf(), pkg.to_owned(), bin.to_owned());
    let path = profile_dir.join(format!("{bin}{}", std::env::consts::EXE_SUFFIX));
    if verified.contains(&key) {
        return path;
    }
    let target_dir = profile_dir
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| workspace.join("target"));
    let profile = profile_dir
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("debug");
    let profile_arg = if profile == "debug" { "dev" } else { profile };
    let status = std::process::Command::new(cargo)
        .args([
            "build",
            "--locked",
            "--offline",
            "-p",
            pkg,
            "--bin",
            bin,
            "--profile",
            profile_arg,
        ])
        .arg("--target-dir")
        .arg(&target_dir)
        .current_dir(workspace)
        .status()
        .expect("build workspace binary for test");
    assert!(status.success(), "building {pkg}/{bin} failed: {status}");
    assert!(
        path.is_file(),
        "Cargo made no executable at {}",
        path.display()
    );
    verified.insert(key);
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn an_existing_binary_is_refreshed_by_cargo() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target/debug");
        fs::create_dir_all(&target).unwrap();
        let bin = target.join("example");
        fs::write(&bin, b"\x7fELF stale").unwrap();
        let cargo = dir.path().join("cargo");
        write_executable(
            &cargo,
            r#"#!/bin/sh
[ "$1" = build ] && [ "$2" = --locked ] && [ "$3" = --offline ] || exit 1
while [ "$#" -gt 0 ]; do
    if [ "$1" = --target-dir ]; then
        printf current > "$2/debug/example"
        printf call >> "$2/calls"
        exit 0
    fi
    shift
done
exit 1
"#,
        )
        .unwrap();
        for _ in 0..2 {
            assert_eq!(
                verified_workspace_binary(
                    cargo.as_os_str(),
                    dir.path(),
                    &target,
                    "fixture",
                    "example"
                ),
                bin
            );
        }
        assert_eq!(fs::read(bin).unwrap(), b"current");
        assert_eq!(fs::read(dir.path().join("target/calls")).unwrap(), b"call");
    }

    #[test]
    fn an_exact_build_uses_its_external_executable() {
        const CHILD: &str = "VLIE_TEST_BUILD_PROBE";
        let executable = std::env::current_exe().unwrap();
        let name = format!("example{}", std::env::consts::EXE_SUFFIX);
        if std::env::var_os(CHILD).is_some() {
            let profile = executable.parent().unwrap().parent().unwrap();
            assert_eq!(workspace_bin("fixture", "example"), profile.join(&name));
            assert!(std::panic::catch_unwind(|| workspace_bin("fixture", "missing")).is_err());
            return;
        }
        let directory = tempfile::tempdir().unwrap();
        let profile = directory.path().join("target/debug");
        let deps = profile.join("deps");
        fs::create_dir_all(&deps).unwrap();
        let probe = deps.join(executable.file_name().unwrap());
        if fs::hard_link(&executable, &probe).is_err() {
            fs::copy(&executable, &probe).unwrap();
        }
        fs::write(profile.join(&name), b"exact executable").unwrap();
        let output = std::process::Command::new(probe)
            .args([
                "--exact",
                "tests::an_exact_build_uses_its_external_executable",
            ])
            .env(CHILD, "1")
            .env("VLIE_TEST_EXACT_BUILD", "1")
            .env("CARGO", directory.path().join("no-cargo"))
            .env_remove("NEXTEST_BIN_EXE_example")
            .env_remove("CARGO_BIN_EXE_example")
            .env_remove("NEXTEST_BIN_EXE_missing")
            .env_remove("CARGO_BIN_EXE_missing")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("1 passed"),
            "{output:?}"
        );
    }

    #[test]
    fn seeding_copies_read_only_store_as_writable_and_preserves_existing_home() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = dir.path().join("store");
        let nested = store.join("caches/9.9.3/groovy-dsl");
        fs::create_dir_all(&nested).expect("store dir");
        let cached = nested.join("compiled.class");
        fs::write(&cached, b"bytecode").expect("store file");

        // Mark store file read-only, matching the prepared store.
        let mut perms = fs::metadata(&cached).expect("metadata").permissions();
        perms.set_readonly(true);
        fs::set_permissions(&cached, perms).expect("readonly");

        let home_a = dir.path().join("home-a");
        seed_gradle_user_home_from(&store, &home_a).expect("seed home a");
        let copied = home_a.join("caches/9.9.3/groovy-dsl/compiled.class");
        assert_eq!(fs::read(&copied).expect("copied"), b"bytecode");
        assert!(
            !fs::metadata(&copied)
                .expect("copied meta")
                .permissions()
                .readonly(),
            "copied file must be writable in the test home"
        );
        // Mutating the test's own home does not affect the store or another home.
        fs::write(&copied, b"mutated-a").expect("mutate copy");
        assert_eq!(fs::read(&cached).expect("store intact"), b"bytecode");

        // Re-seeding an existing home leaves its state intact.
        seed_gradle_user_home_from(&store, &home_a).expect("second seed is a no-op");
        assert_eq!(fs::read(&copied).expect("kept"), b"mutated-a");

        // A second home seeded from the same store sees the original store bytes.
        let home_b = dir.path().join("home-b");
        seed_gradle_user_home_from(&store, &home_b).expect("seed home b");
        assert_eq!(
            fs::read(home_b.join("caches/9.9.3/groovy-dsl/compiled.class")).expect("home b"),
            b"bytecode"
        );
    }

    /// Every entry below `dir`, as a path from it.
    fn entries(dir: &Path) -> Vec<PathBuf> {
        let mut found = Vec::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(current) = stack.pop() {
            for entry in fs::read_dir(&current).expect("a readable directory") {
                let path = entry.expect("a readable entry").path();
                if path.is_dir() {
                    stack.push(path.clone());
                }
                found.push(path.strip_prefix(dir).expect("below").to_path_buf());
            }
        }
        found.sort();
        found
    }

    #[test]
    fn a_variable_that_names_no_directory_fails_and_an_unset_one_seeds_nothing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let home = dir.path().join("home");
        let missing = dir.path().join("missing-store");
        let error = seed_from_named_store(Some(missing.clone().into_os_string()), &home)
            .expect_err("a store that isn't there must not pass as a seeded home")
            .to_string();
        assert!(error.contains(STORE_VAR), "{error}");
        assert!(error.contains(&missing.display().to_string()), "{error}");
        seed_from_named_store(None, &home).expect("no store is set");
        assert_eq!(entries(dir.path()), Vec::<PathBuf>::new());
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_seed_leaves_no_home_behind() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = dir.path().join("store");
        fs::create_dir_all(store.join("caches")).expect("store dir");
        fs::write(store.join("caches/a.bin"), b"a").expect("store file");
        std::os::unix::fs::symlink("a.bin", store.join("caches/link")).expect("link");
        let before = entries(dir.path());

        let error = seed_gradle_user_home_from(&store, &dir.path().join("home"))
            .expect_err("a link the copy leaves out must not pass as a seeded home")
            .to_string();
        assert!(error.contains("caches/link"), "{error}");
        assert_eq!(entries(dir.path()), before);
    }

    #[test]
    fn concurrent_seeds_of_one_home_each_return_a_complete_home() {
        const FILES: usize = 200;
        let dir = tempfile::tempdir().expect("tempdir");
        let store = dir.path().join("store");
        for file in 0..FILES {
            let parent = store.join(format!("caches/{}", file % 10));
            fs::create_dir_all(&parent).expect("store dir");
            fs::write(parent.join(format!("{file}.bin")), b"cached").expect("store file");
        }
        let expected = entries(&store);
        let home = dir.path().join("homes/home");
        let ended = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|threads| {
            for _ in 0..2 {
                threads.spawn(|| {
                    let seeded = seed_gradle_user_home_from(&store, &home);
                    ended.store(true, Ordering::Release);
                    seeded.expect("seeded");
                    assert_eq!(entries(&home), expected);
                });
            }
            for _ in 0..4 {
                threads.spawn(|| {
                    // This caller finds the home of another one.
                    while !home.exists() && !ended.load(Ordering::Acquire) {
                        std::thread::yield_now();
                    }
                    seed_gradle_user_home_from(&store, &home).expect("seeded");
                    assert_eq!(entries(&home), expected);
                });
            }
        });
        assert_eq!(entries(&dir.path().join("homes")).len(), expected.len() + 1);
    }
}
