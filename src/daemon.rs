// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the `vlie` client and the `vlied` daemon agree on: how one call
//! travels, how it ends, and the lock that serializes starting and retiring a
//! daemon (`SPC-0755`).
//!
//! A connection carries one call. The client sends a request whose method is a
//! [`Method`] and whose payload is a [`Call`]. Once the call runs, the daemon
//! grants the client its first [`input_credit`], and one more for each chunk of
//! standard input the call took. It sends the call's output as stream chunks,
//! and one response, an [`Outcome`].

use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind};
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use vlie_ipc::{Endpoint, Message};

/// The most bytes one stream message carries: what a pipe commonly holds, so a
/// chunk is one read, and far below the transport's frame limit.
pub const CHUNK: usize = 64 * 1024;

/// How many standard input chunks may be on their way at once. The daemon
/// queues that many, so input a call doesn't read never keeps it from hearing
/// an interrupt or a lost client. More would only buffer more.
pub const INPUT_WINDOW: usize = 8;

/// Names the directory that holds the run directory, in place of the
/// platform's. Callers that set it have a daemon of their own.
pub const DIRECTORY_VAR: &str = "VLIE_DAEMON_DIR";

/// The ID of the one request on a connection.
pub const CALL_ID: u64 = 1;

/// How often a wait for the startup lock looks again.
const LOCK_POLL: Duration = Duration::from_millis(10);

/// What a request asks the daemon to run.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Method {
    /// One command, run to its end.
    Command,
    /// One language server session over the call's standard streams.
    Lsp,
}

impl Method {
    /// The method's name on the wire.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Method::Command => "command",
            Method::Lsp => "lsp",
        }
    }

    /// The method `name` names, if this build knows one.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        [Method::Command, Method::Lsp]
            .into_iter()
            .find(|method| method.name() == name)
    }
}

/// The method name for daemon administration requests.
pub const CONTROL_METHOD: &str = "daemon";

/// An administration request on the authenticated local channel.
#[derive(Debug, Serialize, Deserialize)]
pub enum Control {
    /// Report process and session metrics.
    Status,
    /// Report workspace sessions.
    List,
    /// Report unsaved buffer paths for a worker belonging to this daemon.
    BufferPaths {
        /// The parent daemon process.
        process: u32,
        /// The absolute workspace root.
        root: OsString,
    },
    /// Drop the session for an absolute root.
    Evict(OsString),
    /// Drain the daemon.
    Stop,
    /// Reclaim cached memory.
    Gc,
}

/// The kind of workspace session reported by the daemon.
#[derive(Copy, Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionKind {
    /// Retained command workspace.
    Check,
    /// Language server workspace.
    Lsp,
}

/// A workspace inspection snapshot.
#[derive(Debug, Serialize, Deserialize)]
pub struct SessionInfo {
    /// Canonical workspace root.
    pub root: String,
    /// Kind of session holding the root.
    pub kind: SessionKind,
    /// Whether a call holds the workspace.
    pub busy: bool,
    /// Whether the daemon dropped the session's database until its next call.
    pub hibernated: bool,
    /// Last measured indexed file count.
    pub files: Option<usize>,
    /// Last measured memo memory in bytes.
    pub memory_bytes: Option<usize>,
}

/// Process inspection snapshot.
#[derive(Debug, Serialize, Deserialize)]
pub struct Status {
    /// Daemon process ID.
    pub pid: u32,
    /// Seconds since startup.
    pub uptime_secs: u64,
    /// Resident memory in bytes, where available.
    pub rss_bytes: Option<u64>,
    /// Number of retained decoded stubs.
    pub stub_memo_size: usize,
    /// Workspaces held by the daemon.
    pub sessions: Vec<SessionInfo>,
    /// Number of connected clients, including this request.
    pub connected_clients: usize,
}

/// The daemon's reply to an administration request.
#[derive(Debug, Serialize, Deserialize)]
pub enum ControlReply {
    /// Process metrics.
    Status(Status),
    /// Workspace metrics.
    List(Vec<SessionInfo>),
    /// Unsaved buffer paths.
    BufferPaths(Vec<OsString>),
    /// Successful operation.
    Done,
    /// Failed operation.
    Error(String),
}

/// Everything about the calling process that decides what a command does.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Call {
    /// The absolute path of the `vlied` beside the client.
    pub engine: OsString,
    /// The command line after the program name.
    pub args: Vec<OsString>,
    /// The client's working directory.
    pub directory: OsString,
    /// The client's whole environment, because build tools and extensions read
    /// variables Vlie can't list.
    pub environment: Vec<(OsString, OsString)>,
    /// The client's file mode creation mask, on Unix.
    pub umask: Option<u32>,
    /// Whether the client's standard output is a terminal, which decides color.
    pub stdout_terminal: bool,
    /// Whether standard output and standard error are one file, as after
    /// `2>&1`. The call then writes both into one stream, which keeps the
    /// order of its lines.
    pub one_stream: bool,
}

/// How a call ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Outcome {
    /// It exited with this code.
    Exited(i32),
    /// This signal ended it.
    Signaled(i32),
    /// It never started, for this reason, so nothing ran and none of its input
    /// was asked for.
    Unstarted(String),
}

/// Encodes a request or response payload.
///
/// # Errors
///
/// Fails when the value can't be serialized.
pub fn to_payload<T: Serialize>(value: &T) -> Result<Vec<u8>, vlie_ipc::Error> {
    Ok(postcard::to_allocvec(value)?)
}

/// Decodes a payload [`to_payload`] made.
///
/// # Errors
///
/// Fails when the bytes are no `T`, or hold more than one.
pub fn from_payload<T: for<'de> Deserialize<'de>>(payload: &[u8]) -> Result<T, vlie_ipc::Error> {
    match postcard::take_from_bytes(payload)? {
        (value, []) => Ok(value),
        _ => Err(vlie_ipc::Error::InvalidFrame),
    }
}

/// The message that lets the client send `chunks` more chunks of standard
/// input. The first one also says that the call runs, so a client reads none
/// of its own input for a call that never starts.
///
/// # Errors
///
/// Fails when the number can't be serialized.
pub fn input_credit(chunks: usize) -> Result<Message, vlie_ipc::Error> {
    Ok(Message::Progress {
        id: CALL_ID,
        payload: to_payload(&chunks)?,
    })
}

/// The address of this user's daemon of this build.
///
/// # Errors
///
/// Fails when the platform, or [`DIRECTORY_VAR`], gives no private directory
/// to hold it.
pub fn endpoint() -> io::Result<Endpoint> {
    match std::env::var_os(DIRECTORY_VAR).filter(|dir| !dir.is_empty()) {
        Some(dir) => Endpoint::in_directory(crate::BUILD_ID, Path::new(&dir)),
        None => Endpoint::for_build(crate::BUILD_ID),
    }
}

/// Runs `action` while holding `endpoint`'s startup lock, or returns `None`
/// when another process still holds it after `patience`.
///
/// The operating system releases the lock when its holder ends, however it
/// ends.
///
/// # Errors
///
/// Fails when the lock file can't be opened or locked.
pub async fn while_locked<T>(
    endpoint: &Endpoint,
    patience: Duration,
    action: impl AsyncFnOnce() -> T,
) -> io::Result<Option<T>> {
    endpoint.create_run_dir()?;
    let mut lock = fd_lock::RwLock::new(open_lock(endpoint)?);
    let started = std::time::Instant::now();
    loop {
        match lock.try_write() {
            Ok(_held) => return Ok(Some(action().await)),
            Err(e) if e.kind() == ErrorKind::WouldBlock => {}
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
        if started.elapsed() >= patience {
            return Ok(None);
        }
        tokio::time::sleep(LOCK_POLL).await;
    }
}

fn open_lock(endpoint: &Endpoint) -> io::Result<File> {
    // The file stays when the lock is released: removing it would let two
    // processes lock two files of one name.
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(endpoint.lock_path())
}

/// This process's file mode creation mask, or `None` where files have none.
///
/// Reading it replaces it for a moment, so a process reads it before it starts
/// a thread that could create a file.
#[must_use]
pub fn umask() -> Option<u32> {
    #[cfg(unix)]
    {
        let mask = rustix::process::umask(rustix::fs::Mode::empty());
        rustix::process::umask(mask);
        Some(widen(mask.bits()))
    }
    #[cfg(not(unix))]
    None
}

/// `mode_t` is narrower than 32 bits on some platforms.
#[cfg(unix)]
fn widen(bits: impl Into<u32>) -> u32 {
    bits.into()
}

/// Sets this process's file mode creation mask, where files have one.
pub fn set_umask(mask: u32) {
    #[cfg(unix)]
    rustix::process::umask(rustix::fs::Mode::from_bits_truncate(mask as _));
    #[cfg(not(unix))]
    let _ = mask;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Arguments, paths and variables needn't be Unicode.
    #[cfg(unix)]
    #[test]
    fn a_call_keeps_bytes_that_are_not_unicode() {
        use std::os::unix::ffi::OsStringExt as _;

        let odd = || OsString::from_vec(vec![b'/', 0xff, 0xfe]);
        let call = Call {
            engine: odd(),
            args: vec!["check".into(), odd()],
            directory: odd(),
            environment: vec![(odd(), odd())],
            umask: Some(0o027),
            stdout_terminal: true,
            one_stream: false,
        };
        let payload = to_payload(&call).unwrap();
        assert_eq!(from_payload::<Call>(&payload).unwrap(), call);
    }

    #[test]
    fn a_payload_with_trailing_bytes_is_refused() {
        let mut payload = to_payload(&Outcome::Exited(1)).unwrap();
        payload.push(0);
        assert!(from_payload::<Outcome>(&payload).is_err());
    }

    /// The lock keeps a second holder out, and a wait for it ends.
    #[test]
    fn the_startup_lock_admits_one_holder() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let id = format!("test-lock-{}", std::process::id());
        let endpoint = Endpoint::for_build(&id).unwrap();
        let second = runtime
            .block_on(while_locked(&endpoint, Duration::ZERO, async || {
                while_locked(&endpoint, Duration::from_millis(30), async || ())
                    .await
                    .unwrap()
            }))
            .unwrap();
        assert_eq!(second, Some(None), "the lock was free or taken twice");
        let released = runtime
            .block_on(while_locked(&endpoint, Duration::ZERO, async || ()))
            .unwrap();
        assert_eq!(released, Some(()));
        std::fs::remove_file(endpoint.lock_path()).unwrap();
    }
}
