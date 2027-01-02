// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! BOLT profile-writer observation and collection.

use super::{TrainError, Trainer};
use crate::release::commands::{Commands, SystemCommands};
use anyhow::{Context, Result, anyhow, bail, ensure};
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};
use vlie_xtask_core::filesystem::{
    OsFiles,
    effects::{EntryKind, FileSystem},
};

/// How long the BOLT runtime may write the profile of one run. It took over a
/// minute for `vavr` on ARM64.
const WRITER_LIMIT: Duration = Duration::from_secs(1800);

/// This process and those that started it, which name the binary as well.
pub(super) fn callers() -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut process = std::process::id().to_string();
    while !matches!(process.as_str(), "" | "0" | "1") && found.insert(process.clone()) {
        let out = Command::new("ps")
            .args(["-o", "ppid=", "-p", &process])
            .output();
        process = match out {
            Ok(o) => String::from_utf8_lossy(&o.stdout).trim().to_owned(),
            Err(_) => break,
        };
    }
    found
}

/// Whether a process other than `callers` names `binary` in its command line.
/// `pgrep` exits with 1 when it finds none, and any other failure is an error:
/// a profile that is still being written must not count as complete.
pub fn runs(pgrep: &Path, binary: &Path, callers: &BTreeSet<String>) -> Result<bool> {
    runs_with(&mut SystemCommands, pgrep, binary, callers)
}

/// Determines whether a process other than the callers names the binary.
///
/// # Errors
/// The command cannot run, the binary's path cannot be encoded, or pgrep fails.
pub fn runs_with(
    commands: &mut impl Commands,
    pgrep: &Path,
    binary: &Path,
    callers: &BTreeSet<String>,
) -> Result<bool> {
    let name = binary
        .to_str()
        .with_context(|| format!("the path {} is not UTF-8", binary.display()))?;
    let output = commands
        .output(
            Command::new(pgrep).args(["-f", &literal_pattern(name)]),
            None,
        )
        .context("running pgrep")?;
    match output.status.code() {
        Some(0) => Ok(String::from_utf8_lossy(&output.stdout)
            .split_whitespace()
            .any(|pid| !callers.contains(pid))),
        Some(1) => Ok(false),
        _ => bail!(
            "pgrep failed: {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ),
    }
}

/// Waits until the writer of `profile` has ended, and returns how long that
/// took.
pub fn wait_for_writer(
    profile: &Path,
    limit: Duration,
    pause: Duration,
    runs: impl FnMut() -> Result<bool>,
) -> Result<Duration> {
    wait_for_writer_with(&OsFiles, &mut SystemClock, profile, limit, pause, runs)
}

/// Monotonic time and sleeping between observations of a profile writer.
pub trait WriterClock {
    /// Current monotonic time.
    fn now(&self) -> Instant;
    /// Waits before polling the writer again.
    fn sleep(&mut self, pause: Duration);
}

struct SystemClock;

impl WriterClock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }
    fn sleep(&mut self, pause: Duration) {
        thread::sleep(pause);
    }
}

/// Waits for the writer to end or for the deadline, reporting the size of its partial output.
///
/// # Errors
/// A process observation fails or the writer outlasts the deadline.
pub fn wait_for_writer_with(
    files: &dyn FileSystem,
    clock: &mut impl WriterClock,
    profile: &Path,
    limit: Duration,
    pause: Duration,
    mut runs: impl FnMut() -> Result<bool>,
) -> Result<Duration> {
    let start = clock.now();
    while runs()? {
        let waited = clock.now().duration_since(start);
        ensure!(
            waited < limit,
            "the BOLT profile writer still runs after {} s and has written {}",
            waited.as_secs(),
            profile_size(files, profile)
        );
        clock.sleep(pause.min(limit - waited));
    }
    Ok(clock.now().duration_since(start))
}

fn profile_size(files: &dyn FileSystem, profile: &Path) -> String {
    files.file_len(profile).map_or_else(
        || "no profile".to_owned(),
        |len| format!("a profile of {len} bytes"),
    )
}

/// The POSIX extended regular expression that matches exactly `text`.
fn literal_pattern(text: &str) -> String {
    let mut pattern = String::with_capacity(text.len());
    for character in text.chars() {
        if r"\.[(*+?{|^$)".contains(character) {
            pattern.push('\\');
        }
        pattern.push(character);
    }
    pattern
}

impl Trainer {
    /// Moves the profile a static binary left to a name of its own.
    ///
    /// The BOLT runtime forks a process from the instrumented binary, which
    /// writes the complete profile to one fixed path after the binary exits,
    /// then exits too. A profile taken earlier is cut off, and the next run
    /// would overwrite this one.
    pub(super) fn collect(&self) -> std::result::Result<(), TrainError> {
        self.collect_with(&mut OsFiles, &mut SystemCommands, |path| {
            wait_for_writer(path, WRITER_LIMIT, Duration::from_millis(100), || {
                runs(Path::new("pgrep"), &self.binary, &self.callers)
            })
        })
    }

    /// Waits for, validates, and renames a static BOLT profile through its effect ports.
    ///
    /// # Errors
    /// Waiting, validation invocation or file operations fail, or the profile is unusable.
    pub fn collect_with(
        &self,
        files: &mut dyn FileSystem,
        commands: &mut impl Commands,
        wait: impl FnOnce(&Path) -> Result<Duration>,
    ) -> std::result::Result<(), TrainError> {
        let Some(path) = &self.static_profile else {
            return Ok(());
        };
        let merge_fdata = self
            .merge_fdata
            .as_deref()
            .ok_or_else(|| anyhow!("--static-profile requires --merge-fdata"))?;
        let waited = wait(path)?;
        if waited >= Duration::from_secs(10) {
            let _ = writeln!(
                std::io::stdout(),
                "the BOLT profile writer ended after {} s and left {}",
                waited.as_secs(),
                profile_size(files, path)
            );
        }
        let nonempty = match files.entry_kind(path) {
            Ok(EntryKind::File) => files.file_len(path).is_some_and(|len| len > 0),
            Ok(_) => {
                return Err(TrainError::Failure(anyhow!(
                    "{} is not a regular profile",
                    path.display()
                )));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Err(error) => return Err(error.into()),
        };
        let usable = nonempty
            && commands
                .status(
                    Command::new(merge_fdata)
                        .arg(path)
                        .stdout(Stdio::null())
                        .stderr(Stdio::null()),
                    None,
                )?
                .success();
        if !usable {
            match files.remove_file(path) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
            return Err(TrainError::UnusableProfile);
        }
        let n = self
            .collected
            .load(Ordering::SeqCst)
            .checked_add(1)
            .context("BOLT profile count overflow")?;
        files.rename(path, &profile_name(path, n))?;
        self.collected.store(n, Ordering::SeqCst);
        Ok(())
    }
}

pub(super) fn profile_name(path: &Path, number: usize) -> PathBuf {
    let mut renamed = OsString::from(path.as_os_str());
    renamed.push(format!(".{number}"));
    renamed.into()
}
