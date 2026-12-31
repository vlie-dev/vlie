// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the tests of several crates share: a configuration root of its own
//! for each test process, and writing a program that a test then runs.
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
//! | Seeding a Gradle home copies read-only store files as writable without mutating the store | unit | — | `tests::seeding_copies_read_only_store_as_writable_and_preserves_existing_home` |
//! | Each test process has an empty configuration root of its own, whatever root its caller has, and removes it at its end | configuration | — | `tests/it/config_home.rs::a_test_process_leaves_the_configuration_root_of_its_caller` |
//! | A test may give its own executable a configuration root | configuration | — | `tests/it/config_home.rs::a_test_run_again_by_a_test_keeps_the_root_it_is_given` |
//! | Tools that mise manages keep their versions when the root changes | configuration | — | `config_home::tests::mise_keeps_the_configuration_the_caller_had` |

mod config_home;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub use config_home::TEST_CONFIG_HOME_ENV;

/// Environment variable pointing to a prepared, read-only Gradle store whose
/// derived caches seed each test's isolated `GRADLE_USER_HOME`.
pub const VLIE_TEST_GRADLE_STORE_ENV: &str = "VLIE_TEST_GRADLE_STORE";

/// Seed `dest` from the prepared read-only store named by
/// [`VLIE_TEST_GRADLE_STORE_ENV`], when that variable names an existing
/// directory and `dest` does not exist yet.
///
/// # Errors
///
/// Fails when the store cannot be read or `dest` cannot be written.
pub fn seed_gradle_user_home(dest: &Path) -> io::Result<()> {
    if dest.exists() {
        return Ok(());
    }
    let Some(store) = std::env::var_os(VLIE_TEST_GRADLE_STORE_ENV) else {
        return Ok(());
    };
    let store = PathBuf::from(store);
    if !store.is_dir() {
        return Ok(());
    }
    seed_gradle_user_home_from(&store, dest)
}

/// Seed `dest` from the prepared read-only Gradle store at `store` when
/// `dest` does not exist yet. Every copied file and directory is made
/// owner-writable so Gradle can lock and extend its own home without touching
/// `store`.
///
/// # Errors
///
/// Fails when `store` cannot be read or `dest` cannot be written.
pub fn seed_gradle_user_home_from(store: &Path, dest: &Path) -> io::Result<()> {
    if dest.exists() {
        return Ok(());
    }
    let mut stack = vec![(store.to_path_buf(), dest.to_path_buf())];
    while let Some((src_dir, dst_dir)) = stack.pop() {
        fs::create_dir_all(&dst_dir)?;
        for entry in fs::read_dir(&src_dir)? {
            let entry = entry?;
            let file_type = entry.file_type()?;
            let src_path = entry.path();
            let dst_path = dst_dir.join(entry.file_name());
            if file_type.is_dir() {
                stack.push((src_path, dst_path));
            } else if file_type.is_file() {
                fs::copy(&src_path, &dst_path)?;
                make_owner_writable(&dst_path)?;
            }
        }
    }
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
