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
    if let Some(directory) = path.parent()
        && !directory.as_os_str().is_empty()
    {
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
    limit: RecordLimit,
}

impl RotatingLog {
    /// Opens the rotating log at `path`.
    ///
    /// # Errors
    /// If the log cannot be opened.
    pub fn open(path: &Path) -> io::Result<Self> {
        Self::with_limit(path, LIMIT)
    }

    /// Open a rotating log with an explicit size limit in bytes.
    ///
    /// # Errors
    /// Returns an error when the log cannot be opened.
    pub fn with_limit(path: &Path, limit: u64) -> io::Result<Self> {
        open(path)?;
        Ok(Self {
            path: path.to_path_buf(),
            limit: RecordLimit::new(limit),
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
}

/// Limits the encoded record without copying its prefix.
#[derive(Copy, Clone, Debug)]
pub struct RecordLimit(u64);

impl RecordLimit {
    /// Limit in bytes including the truncation marker.
    pub fn new(bytes: u64) -> Self {
        Self(bytes)
    }

    /// The borrowed record prefix and truncation marker that fit one file.
    pub fn bounded<'a>(&self, record: &'a [u8]) -> (&'a [u8], &'static [u8]) {
        let limit = usize::try_from(self.0).unwrap_or(usize::MAX);
        if record.len() <= limit {
            return (record, &[]);
        }
        let marker = &CUT[..limit.min(CUT.len())];
        (&record[..limit - marker.len()], marker)
    }
}

impl io::Write for RotatingLog {
    fn write(&mut self, record: &[u8]) -> io::Result<usize> {
        let (prefix, marker) = self.limit.bounded(record);
        let bounded_len = prefix.len() + marker.len();
        let _lock = lock_log(&self.path)?;
        let mut file = open(&self.path)?;
        let length = file.metadata()?.len();
        if length > 0 && length.saturating_add(bounded_len as u64) > self.limit.0 {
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

impl RotatingLog {
    /// Copy a stream into the rotating log until it ends.
    ///
    /// # Errors
    /// Returns any non-interrupted input error or a log write failure.
    pub fn copy_from(&mut self, mut input: impl Read) -> io::Result<()> {
        let mut chunk = vec![0; CHUNK];
        loop {
            match input.read(&mut chunk) {
                Ok(0) => return Ok(()),
                Ok(read) => self.write_all(&chunk[..read])?,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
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
    let relayed = RotatingLog::open(path).and_then(|mut log| log.copy_from(io::stdin().lock()));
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
    let abs_path = std::path::absolute(path)?;
    let work_dir = match abs_path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let mut command = Command::new(std::env::current_exe()?);
    command
        .arg(RELAY_ARG)
        .arg(&abs_path)
        // Like the daemon, it keeps no client's directory in use.
        .current_dir(work_dir)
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
