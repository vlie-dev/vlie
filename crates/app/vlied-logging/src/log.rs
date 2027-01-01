// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The daemon's log file, rotated by size (`SPC-0755`).
//!
//! The daemon, its workers and the relay of its standard error all add to it
//! through [`RotatingLog`], one at a time under the log's lock. The rolling
//! appenders on crates.io rotate by time or serve one process.

use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, PipeWriter, Read, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use vlie::daemon::{CHUNK, LOG_KEPT, lock_log, log_generation};

use vlied_output::streams::report;

/// The argument that makes an engine process the relay of standard error.
pub const RELAY_ARG: &str = "--log-relay";

/// The size no log file grows past.
const LIMIT: u64 = 10 * 1024 * 1024;

/// What ends a record that was cut to the limit.
const CUT: &[u8] = b"~\n";

/// Opens the log at `path` to add to it, creating it and its directory for
/// this user alone.
fn open(path: &Path) -> io::Result<File> {
    if let Some(directory) = path.parent() {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(directory)?;
    }
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// A log that is rotated before a record would take it past its limit. Each
/// write is one record, and finds the file another process may have rotated.
pub struct RotatingLog {
    path: PathBuf,
    limit: u64,
}

impl RotatingLog {
    /// Opens the rotating log at `path`.
    ///
    /// # Errors
    /// If the log cannot be opened.
    pub fn open(path: &Path) -> io::Result<Self> {
        Self::with_limit(path, LIMIT)
    }

    fn with_limit(path: &Path, limit: u64) -> io::Result<Self> {
        open(path)?;
        Ok(Self {
            path: path.to_path_buf(),
            limit,
        })
    }

    fn rotate(&self) -> io::Result<()> {
        for older in (1..LOG_KEPT).rev() {
            let from = log_generation(&self.path, older - 1);
            match fs::rename(from, log_generation(&self.path, older)) {
                Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
        Ok(())
    }

    /// The borrowed record prefix and truncation marker that fit one file.
    fn bounded<'a>(&self, record: &'a [u8]) -> (&'a [u8], &'static [u8]) {
        let limit = usize::try_from(self.limit).unwrap_or(usize::MAX);
        if record.len() <= limit {
            return (record, &[]);
        }
        let marker = &CUT[..limit.min(CUT.len())];
        (&record[..limit - marker.len()], marker)
    }
}

impl io::Write for RotatingLog {
    fn write(&mut self, record: &[u8]) -> io::Result<usize> {
        let (prefix, marker) = self.bounded(record);
        let bounded_len = prefix.len() + marker.len();
        let _lock = lock_log(&self.path)?;
        let mut file = open(&self.path)?;
        let length = file.metadata()?.len();
        if length > 0 && length.saturating_add(bounded_len as u64) > self.limit {
            if self.rotate().is_ok() {
                file = open(&self.path)?;
            } else {
                // The newest record matters more than the ones before it,
                // and the disk must not fill. Windows lets no handle that
                // only appends shorten a file.
                OpenOptions::new()
                    .write(true)
                    .truncate(true)
                    .open(&self.path)?;
            }
        }
        file.write_all(prefix)?;
        file.write_all(marker)?;
        Ok(record.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Copies `input` into the log until it ends.
fn copy(mut input: impl Read, log: &mut RotatingLog) -> io::Result<()> {
    let mut chunk = vec![0; CHUNK];
    loop {
        match input.read(&mut chunk) {
            Ok(0) => return Ok(()),
            Ok(read) => log.write_all(&chunk[..read])?,
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

/// Be the relay: adds standard input to the log at `path`, and returns the
/// exit code once the daemon that writes it has ended.
pub fn relay(path: &Path) -> i32 {
    // Away from the terminal of the client that started it. It fails only for
    // a process that already leads its group, which a spawned one doesn't.
    #[cfg(unix)]
    let _ = rustix::process::setsid();
    let relayed = RotatingLog::open(path).and_then(|mut log| copy(io::stdin().lock(), &mut log));
    match relayed {
        Ok(()) => 0,
        Err(e) => {
            report(format_args!("vlied: the log relay failed: {e}"));
            1
        }
    }
}

/// Where a daemon's standard error goes: into a relay process, which keeps
/// the log bounded and still gets what a dying daemon writes. The relay is the
/// starter's child, so it isn't among the processes of the daemon's calls.
/// Without one it is the log file itself, outside the limit, and the log says
/// so.
///
/// # Errors
/// If the log cannot be opened or written.
pub fn stderr(path: &Path) -> io::Result<Stdio> {
    let mut log = RotatingLog::open(path)?;
    match spawn_relay(path) {
        Ok(output) => Ok(output.into()),
        Err(e) => {
            writeln!(log, "standard error isn't rotated: {e}")?;
            Ok(open(path)?.into())
        }
    }
}

/// Starts the relay and returns the end of its input that the daemon writes.
///
/// The two processes hold the ends of one pipe, so it works for as long as
/// they run. The input of a child made with [`Stdio::piped`] doesn't on
/// Windows: std passes such a pipe to another process through a thread of this
/// one, which ends once the daemon serves.
fn spawn_relay(path: &Path) -> io::Result<PipeWriter> {
    let (input, output) = io::pipe()?;
    let mut command = Command::new(std::env::current_exe()?);
    command
        .arg(RELAY_ARG)
        .arg(path)
        // Like the daemon, it keeps no client's directory in use.
        .current_dir(path.parent().unwrap_or(path))
        .stdin(input)
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;

        use windows_sys::Win32::System::Threading::{CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW};

        command.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
    }
    command.spawn()?;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(path: &Path) -> String {
        fs::read_to_string(path).unwrap()
    }

    #[test]
    fn the_log_rotates_at_its_limit_and_keeps_three_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state/vlie/vlied-x.log");
        let mut log = RotatingLog::with_limit(&path, 8).unwrap();
        for record in ["one\n", "two\n", "three\n", "four\n", "five\n"] {
            log.write_all(record.as_bytes()).unwrap();
        }
        assert_eq!(read(&path), "five\n");
        assert_eq!(read(&log_generation(&path, 1)), "four\n");
        assert_eq!(read(&log_generation(&path, 2)), "three\n");
        assert!(!log_generation(&path, 3).exists());
    }

    #[test]
    fn no_record_takes_a_file_past_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vlied-x.log");
        let mut log = RotatingLog::open(&path).unwrap();
        let limit = usize::try_from(LIMIT).unwrap();
        log.write_all(&vec![b'a'; limit]).unwrap();
        assert!(!log_generation(&path, 1).exists(), "it fits exactly");
        log.write_all(&vec![b'b'; limit + 100]).unwrap();
        let cut = fs::read(&path).unwrap();
        assert_eq!(cut.len(), limit);
        assert!(cut.ends_with(CUT));
        assert!(cut[..limit - CUT.len()].iter().all(|byte| *byte == b'b'));
        assert_eq!(fs::metadata(log_generation(&path, 1)).unwrap().len(), LIMIT);
    }

    #[test]
    fn truncation_borrows_the_record_prefix_and_respects_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let record = b"longer than the file\n";
        for limit in 0..=record.len() + 2 {
            let path = dir.path().join(format!("vlied-{limit}.log"));
            let mut log = RotatingLog::with_limit(&path, limit as u64).unwrap();
            let (prefix, marker) = log.bounded(record);
            assert_eq!(prefix.as_ptr(), record.as_ptr());
            let expected = if limit >= record.len() {
                record.to_vec()
            } else {
                let mut expected = record[..limit.saturating_sub(CUT.len())].to_vec();
                expected.extend(CUT.iter().take(limit));
                expected
            };
            assert_eq!([prefix, marker].concat(), expected);
            assert_eq!(log.write(record).unwrap(), record.len());
            assert_eq!(fs::read(path).unwrap(), expected);
        }
    }

    #[test]
    fn log_creation_lock_and_reopen_failures_are_reported() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vlied.log");
        fs::write(&path, "existing").unwrap();
        assert!(RotatingLog::open(&path.join("nested.log")).is_err());
        let mut log = RotatingLog::open(&path).unwrap();
        let mut lock_path = path.as_os_str().to_os_string();
        lock_path.push(".writers");
        fs::create_dir(&lock_path).unwrap();
        assert!(log.write_all(b"record").is_err());
        assert_eq!(read(&path), "existing");
        fs::remove_dir(&lock_path).unwrap();
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(RotatingLog::open(&path).is_err());
        assert!(copy(&b"relayed record"[..], &mut log).is_err());
    }

    /// A log that can't be renamed keeps its newest record alone.
    #[test]
    fn a_log_that_cannot_rotate_starts_over() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vlied-x.log");
        // The older file can't take the place of a directory that holds one.
        let oldest = log_generation(&path, 2);
        fs::create_dir(&oldest).unwrap();
        fs::write(oldest.join("held"), "").unwrap();
        fs::write(log_generation(&path, 1), "old\n").unwrap();
        let mut log = RotatingLog::with_limit(&path, 8).unwrap();
        for record in ["one\n", "two\n", "three\n", "4\n"] {
            log.write_all(record.as_bytes()).unwrap();
        }
        assert_eq!(read(&path), "three\n4\n");
        assert_eq!(read(&log_generation(&path, 1)), "old\n");
    }

    /// What the relay reads from the daemon's standard error rotates too.
    #[test]
    fn relayed_output_rotates() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vlied-x.log");
        let mut log = RotatingLog::with_limit(&path, 8).unwrap();
        copy(&b"fatal: overflow\n"[..], &mut log).unwrap();
        copy(&b"again\n"[..], &mut log).unwrap();
        assert_eq!(read(&path), "again\n");
        assert_eq!(read(&log_generation(&path, 1)), "fatal:~\n");
    }

    #[test]
    fn relay_retries_interrupted_reads_and_reports_other_read_errors() {
        struct InterruptedThenFailed {
            step: usize,
        }

        impl Read for InterruptedThenFailed {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                self.step += 1;
                match self.step {
                    1 => Err(ErrorKind::Interrupted.into()),
                    2 => {
                        buf[..3].copy_from_slice(b"ok\n");
                        Ok(3)
                    }
                    _ => Err(io::Error::other("relay read failed")),
                }
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vlied.log");
        let mut log = RotatingLog::open(&path).unwrap();
        let error = copy(InterruptedThenFailed { step: 0 }, &mut log).unwrap_err();
        assert_eq!(error.to_string(), "relay read failed");
        assert_eq!(read(&path), "ok\n");
    }

    /// Writers with handles of their own, as workers have, lose no retained
    /// record to each other's rotations and tear none.
    #[test]
    fn concurrent_writers_share_the_rotation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vlied-x.log");
        std::thread::scope(|scope| {
            for writer in 0..4 {
                let path = &path;
                scope.spawn(move || {
                    let mut log = RotatingLog::with_limit(path, 64).unwrap();
                    for number in 0..100 {
                        let record = format!("w{writer} {number:03}\n");
                        log.write_all(record.as_bytes()).unwrap();
                    }
                });
            }
        });
        for generation in 0..LOG_KEPT {
            let text = read(&log_generation(&path, generation));
            assert!(text.len() <= 64, "{text:?}");
            assert!(text.ends_with('\n'), "{text:?}");
            assert!(text.lines().all(|line| line.len() == 6), "{text:?}");
        }
        assert!(!log_generation(&path, LOG_KEPT).exists());
    }
}
