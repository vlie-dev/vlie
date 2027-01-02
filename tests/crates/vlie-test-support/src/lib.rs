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
//! | A written program runs while other threads start processes. | concurrency or cancellation | — | `tests/it/programs.rs::a_written_program_runs_while_other_threads_start_processes` |
//! | Writing and copying do not depend on the caller's `PATH`. | a pure data structure or algorithm | — | `tests/it/programs.rs::a_program_is_written_and_copied_with_an_empty_path` |
//! | A copied program replaces one that is still open for writing. | concurrency or cancellation | — | `tests/it/programs.rs::a_copy_replaces_a_file_still_open_for_writing` |
//! | Seeding a Gradle home copies read-only store files as writable without mutating the store. | a pure data structure or algorithm | — | `tests/it/gradle_store.rs::seeding_copies_read_only_store_as_writable_and_preserves_existing_home` |
//! | A store variable that names no directory fails instead of leaving the home unseeded. | error path that no source file can reach | — | `tests/it/gradle_store.rs::seed_gradle_user_home_honors_store_env_variable` |
//! | A seeding that fails on a symlink leaves no home or staging directory behind. | error path that no source file can reach | — | `tests/it/gradle_store.rs::a_failed_seed_on_a_symlink_leaves_no_home_or_staging_behind` |
//! | Concurrent callers seeding one home each observe a complete home. | concurrency or cancellation | — | `tests/it/gradle_store.rs::concurrent_seeds_of_one_home_each_return_a_complete_home` |
//! | Each test process receives an isolated configuration root and removes it at exit. | configuration, project-model or command-line parsing | — | `tests/it/config_home.rs::a_test_process_leaves_the_configuration_root_of_its_caller_and_cleans_up_on_exit` |
//! | A child test process spawned by a test keeps the configuration root it is given. | configuration, project-model or command-line parsing | — | `tests/it/config_home.rs::a_test_run_again_by_a_test_keeps_the_root_it_is_given` |
//! | Tools managed by mise keep their caller configuration across `XDG_CONFIG_HOME` isolation. | configuration, project-model or command-line parsing | — | `tests/it/config_home.rs::mise_global_config_preservation_handles_all_caller_env_combinations` |
//! | `isolate_cargo_environment` removes coverage and wrapper variables and sets `CARGO_TARGET_DIR`. | configuration, project-model or command-line parsing | — | `tests/it/workspace_and_env.rs::isolate_cargo_environment_strips_coverage_and_build_vars_and_sets_target_dir` |
//! | `workspace_bin` honors nextest/cargo env vars, exact-build siblings, and once-per-process Cargo refresh. | configuration, project-model or command-line parsing | — | `tests/it/workspace_and_env.rs::workspace_bin_refreshes_stale_local_binary_once_per_process` |
//! | `installed_jdk` prefers explicit env vars before `JAVA_HOME` siblings and canonicalizes results. | configuration, project-model or command-line parsing | — | `tests/it/workspace_and_env.rs::installed_jdk_prefers_explicit_env_then_java_home_siblings_and_canonicalizes` |
//! | `lacks` skips off CI and panics on CI when a prerequisite is missing. | error path that no source file can reach | — | `tests/it/workspace_and_env.rs::lacks_returns_false_when_present_skips_off_ci_and_panics_on_ci` |
//! | Only the allocations of measured code and its thread are counted. | a pure data structure or algorithm | — | `tests/crates/vlie-test-support-tests/tests/allocations.rs::allocations_of_the_measured_code_alone_are_counted` |
//! | Growing a heap allocation counts as an allocation. | a pure data structure or algorithm | — | `tests/crates/vlie-test-support-tests/tests/allocations.rs::growing_an_allocation_counts` |
//! | Shrinking a heap allocation counts as an allocation. | a pure data structure or algorithm | — | `tests/crates/vlie-test-support-tests/tests/allocations.rs::shrinking_an_allocation_counts` |

pub mod allocations;
pub mod class_file;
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
