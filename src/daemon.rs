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

mod os_text;

use std::ffi::OsString;
use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use vlie_ipc::{Endpoint, Message, Token};

/// Maximum byte length of a validated [`RequestId`].
const MAX_REQUEST_ID_LEN: usize = 64;

/// A unique correlation identifier assigned to one daemon request and carried
/// across the client, `vlied`, and any worker process it spawns (`SPC-0755`).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct RequestId(String);

impl RequestId {
    /// Generates a fresh identifier unique across concurrent processes and calls.
    #[must_use]
    pub fn generate() -> Self {
        static SEQUENCE: AtomicU64 = AtomicU64::new(1);
        let pid = std::process::id();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let seq = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        Self(format!("{pid:x}-{nanos:x}-{seq:x}"))
    }

    /// Validates and constructs an identifier from ASCII token characters.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        let valid = !value.is_empty()
            && value.len() <= MAX_REQUEST_ID_LEN
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        valid.then(|| Self(value.to_owned()))
    }

    /// Borrows the identifier as a string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for RequestId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl TryFrom<String> for RequestId {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(&value).ok_or("invalid request identifier")
    }
}

impl From<RequestId> for String {
    fn from(id: RequestId) -> Self {
        id.0
    }
}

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

/// Holds the daemon address in place of the local per-user endpoint.
pub const ADDRESS_VAR: &str = "VLIE_DAEMON_ADDRESS";

/// Alias of [`ADDRESS_VAR`], read when [`ADDRESS_VAR`] is unset.
pub const ADDRESS_ALIAS_VAR: &str = "VLIE_DAEMON_ADDR";

/// Holds the bearer token of a `tcp://` address.
pub const TOKEN_VAR: &str = "VLIE_DAEMON_TOKEN";

/// Holds the path to a file containing the bearer token of a `tcp://` address.
pub const TOKEN_FILE_VAR: &str = "VLIE_DAEMON_TOKEN_FILE";

/// Holds semicolon-separated client-to-daemon path mappings.
pub const PATH_MAP_VAR: &str = "VLIE_PATH_MAP";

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
    /// A replacement language server connection after daemon loss.
    LspReconnect,
}

impl Method {
    /// The method's name on the wire.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Method::Command => "command",
            Method::Lsp => "lsp",
            Method::LspReconnect => "lsp-reconnect",
        }
    }

    /// Whether this call carries a language server session.
    #[must_use]
    pub fn is_lsp(self) -> bool {
        matches!(self, Self::Lsp | Self::LspReconnect)
    }

    /// The method `name` names, if this build knows one.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        [Method::Command, Method::Lsp, Method::LspReconnect]
            .into_iter()
            .find(|method| method.name() == name)
    }
}

/// One query of a registered [`Control::EditorSession`].
#[derive(Debug, Serialize, Deserialize)]
pub struct OverlayQuery {
    /// Tells the answer to this query from a late one to an earlier query.
    pub number: u64,
    /// The absolute paths asked about.
    pub paths: Vec<OsString>,
}

/// A registered session's answer to an [`OverlayQuery`].
#[derive(Debug, Serialize, Deserialize)]
pub struct OverlayAnswer {
    /// The query's number.
    pub number: u64,
    /// Each file asked about that the session holds with unsaved changes,
    /// with the session's description.
    pub held: Vec<(OsString, String)>,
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
    /// Report unsaved buffers, path and text, for a worker belonging to this
    /// daemon.
    EditorBuffers {
        /// The parent daemon process.
        process: u32,
        /// The absolute workspace root.
        root: OsString,
    },
    /// Report which of these files an editor session holds with unsaved
    /// changes, whatever workspace the session has open.
    UnsavedOverlays {
        /// Absolute file paths.
        paths: Vec<OsString>,
    },
    /// Register a language server that runs in a worker of this daemon,
    /// which holds its own buffers. The daemon answers with an empty progress
    /// message, then sends one for each query, and the registration lasts as
    /// long as the connection.
    EditorSession {
        /// The parent daemon process.
        process: u32,
    },
    /// Drop the session for an absolute root.
    Evict(OsString),
    /// Drain the daemon.
    Stop,
    /// Reclaim cached memory.
    Gc,
    /// Say whether this daemon listens at an address besides its endpoint.
    Serves {
        /// The additional address, if any.
        address: Option<String>,
        /// Daemon-wide workspace roots.
        #[serde(with = "os_text::list")]
        allow_roots: Vec<OsString>,
        /// Workspace roots authorized by the configured token.
        #[serde(with = "os_text::list")]
        token_roots: Vec<OsString>,
        /// Authorized mapped library roots.
        #[serde(with = "os_text::list")]
        library_roots: Vec<OsString>,
    },
    /// Record Chrome trace JSON to an absolute output path until cancelled.
    Trace {
        /// Absolute path to write the Chrome trace JSON file.
        output: OsString,
    },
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
    /// Canonical repository group identifier (hex).
    #[serde(default)]
    pub repo_group: Option<String>,
    /// Interned entries shared across sibling sessions in this repository group.
    #[serde(default)]
    pub shared_entries: Option<usize>,
    /// Delta file count when attached to a warm sibling worktree.
    #[serde(default)]
    pub delta_files: Option<usize>,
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
    /// The daemon's log file, or `None` for a foreground daemon, which logs
    /// to its standard error.
    pub log: Option<OsString>,
    /// Number of reconnecting editor calls admitted by this daemon.
    pub reconnects: usize,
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
    /// Unsaved buffers, each a path and its text.
    EditorBuffers(Vec<(OsString, String)>),
    /// The files asked about that hold unsaved changes, each with a
    /// description of the session that holds them.
    UnsavedOverlays(Vec<(OsString, String)>),
    /// Successful operation.
    Done,
    /// Whether the daemon listens at the address asked about.
    Serves(bool),
    /// Failed operation.
    Error(String),
}

/// Everything about the calling process that decides what a command does.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Call {
    /// Correlation identifier shared by the client, daemon, and any worker.
    pub request_id: RequestId,
    /// Process ID of the calling client, for request tracing.
    pub client_pid: u32,
    /// The absolute path of the `vlied` beside the client. A daemon reached
    /// at an address runs its own, and the client sends none.
    #[serde(with = "os_text::one")]
    pub engine: OsString,
    /// The command line after the program name.
    #[serde(with = "os_text::list")]
    pub args: Vec<OsString>,
    /// Directory mappings declared by the client when it attaches.
    pub path_map: Vec<String>,
    /// The client's working directory.
    #[serde(with = "os_text::one")]
    pub directory: OsString,
    /// The client's environment, because build tools and extensions read
    /// variables Vlie can't list, without [`TOKEN_VAR`]. Empty for a daemon
    /// reached at an address, which runs the call in its own.
    #[serde(with = "os_text::pairs")]
    pub environment: Vec<(OsString, OsString)>,
    /// The client's file mode creation mask, on Unix.
    pub umask: Option<u32>,
    /// Whether the client's standard output is a terminal, which decides color.
    pub stdout_terminal: bool,
    /// Whether the client's standard error is a terminal, which decides live
    /// sync progress.
    pub stderr_terminal: bool,
    /// Whether standard output and standard error are one file, as after
    /// `2>&1`. The call then writes both into one stream, which keeps the
    /// order of its lines.
    pub one_stream: bool,
    /// Whether this caller suppresses release notices for its editor session.
    pub no_release_check: bool,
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
    /// The daemon is draining an open language server session.
    ReconnectLsp,
    /// A policy refused the requested attachment. The client must not retry it as standalone.
    Refused(String),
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

/// The token of a `tcp://` address: what `file` holds, else the file named by
/// [`TOKEN_FILE_VAR`], or else [`TOKEN_VAR`].
///
/// # Errors
///
/// Fails when the file can't be read or holds no token.
pub fn token(file: Option<&Path>) -> io::Result<Option<Token>> {
    token_with(file, |key| std::env::var_os(key))
}

fn token_with(
    file: Option<&Path>,
    var: impl Fn(&str) -> Option<OsString>,
) -> io::Result<Option<Token>> {
    match file {
        Some(file) => Token::from_file(file).map(Some),
        None => {
            if let Some(path) = var(TOKEN_FILE_VAR).filter(|v| !v.is_empty()) {
                return Token::from_file(Path::new(&path)).map(Some);
            }
            Ok(var(TOKEN_VAR).and_then(|value| value.to_str().and_then(Token::new)))
        }
    }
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

/// The log file of this build's daemon: `vlie/vlied-<build_id>.log` in the
/// user's state directory, which is `$XDG_STATE_HOME` or `~/.local/state` on
/// Linux, `~/Library/Logs` on macOS and `%LOCALAPPDATA%` on Windows. A daemon
/// of its own, named by [`DIRECTORY_VAR`], logs in that directory. Without
/// any of these the log stays in `endpoint`'s run directory.
#[must_use]
pub fn log_path(endpoint: &Endpoint) -> PathBuf {
    let name = log_name(crate::BUILD_ID);
    match log_directory(Platform::current(), |key| std::env::var_os(key)) {
        Some(directory) => directory.join("vlie").join(name),
        None => endpoint.run_dir().join(name),
    }
}

/// The log's file name. A character that can't be in a file name everywhere
/// is replaced, so a build ID never leaves the log directory.
fn log_name(build_id: &str) -> String {
    let id: String = build_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '+' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("vlied-{id}.log")
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Platform {
    Linux,
    MacOs,
    Windows,
}

impl Platform {
    fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Linux
        }
    }
}

/// The directory that holds Vlie's `vlie` log directory. Relative and empty
/// values name none, because the client and the daemon run in different
/// directories.
fn log_directory(platform: Platform, var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let set = |key: &str| {
        var(key)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    set(DIRECTORY_VAR).or_else(|| match platform {
        Platform::Linux => {
            set("XDG_STATE_HOME").or_else(|| set("HOME").map(|home| home.join(".local/state")))
        }
        Platform::MacOs => set("HOME").map(|home| home.join("Library/Logs")),
        Platform::Windows => set("LOCALAPPDATA")
            .or_else(|| set("USERPROFILE").map(|home| home.join("AppData/Local"))),
    })
}

/// The log files kept, the one being written included.
pub const LOG_KEPT: usize = 3;

/// The `generation`th newest file of the log at `path`: `path` itself, then
/// `.1` and `.2`.
#[must_use]
pub fn log_generation(path: &Path, generation: usize) -> PathBuf {
    if generation == 0 {
        return path.to_path_buf();
    }
    let mut name = OsString::from(path);
    name.push(format!(".{generation}"));
    name.into()
}

/// Locks the log at `path` against every other writer, to add to it or
/// rotate it. The lock ends when the returned file drops.
///
/// # Errors
///
/// Fails when the lock file beside the log can't be opened or locked.
pub fn lock_log(path: &Path) -> io::Result<File> {
    let lock = open_log_lock(path)?;
    lock.lock()?;
    Ok(lock)
}

/// Locks the log at `path` against rotation, to read its files as one.
/// Returns `None` when there is no directory yet, and so no log.
///
/// # Errors
///
/// Fails when the lock file beside the log can't be opened or locked.
pub fn share_log(path: &Path) -> io::Result<Option<File>> {
    match open_log_lock(path) {
        Ok(lock) => {
            lock.lock_shared()?;
            Ok(Some(lock))
        }
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn open_log_lock(path: &Path) -> io::Result<File> {
    let mut name = OsString::from(path);
    name.push(".writers");
    let mut options = OpenOptions::new();
    options.create(true).truncate(false).read(true).write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(name)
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
            request_id: RequestId::generate(),
            client_pid: 42,
            engine: odd(),
            args: vec!["check".into(), odd()],
            directory: odd(),
            path_map: vec!["/workspace:/host/workspace".into()],
            environment: vec![(odd(), odd())],
            umask: Some(0o027),
            stdout_terminal: true,
            stderr_terminal: true,
            one_stream: false,
            no_release_check: true,
        };
        let payload = to_payload(&call).unwrap();
        assert_eq!(from_payload::<Call>(&payload).unwrap(), call);
    }

    #[test]
    fn the_log_is_in_the_platform_state_directory() {
        let root = if cfg!(windows) { r"C:\" } else { "/" };
        let at = |path: &str| PathBuf::from(format!("{root}{path}"));
        let find = |platform, set: &[(&str, &str)]| {
            log_directory(platform, |key| {
                set.iter()
                    .find(|(name, _)| *name == key)
                    .map(|(_, value)| match *value {
                        "" | "relative" => OsString::from(*value),
                        path => at(path).into_os_string(),
                    })
            })
        };
        let home = [("HOME", "h")];
        assert_eq!(
            find(Platform::Linux, &home),
            Some(at("h").join(".local/state"))
        );
        assert_eq!(
            find(Platform::MacOs, &home),
            Some(at("h").join("Library/Logs"))
        );
        let state = [("HOME", "h"), ("XDG_STATE_HOME", "state")];
        assert_eq!(find(Platform::Linux, &state), Some(at("state")));
        let relative = [("HOME", "h"), ("XDG_STATE_HOME", "relative")];
        assert_eq!(
            find(Platform::Linux, &relative),
            Some(at("h").join(".local/state"))
        );
        let local = [("LOCALAPPDATA", "local"), ("USERPROFILE", "u")];
        assert_eq!(find(Platform::Windows, &local), Some(at("local")));
        assert_eq!(
            find(Platform::Windows, &local[1..]),
            Some(at("u").join("AppData/Local"))
        );
        let own = [("HOME", "h"), (DIRECTORY_VAR, "own")];
        assert_eq!(find(Platform::Linux, &own), Some(at("own")));
        assert_eq!(find(Platform::Linux, &[("HOME", "")]), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_status_keeps_a_log_path_that_is_not_unicode() {
        use std::os::unix::ffi::OsStringExt as _;

        let log = OsString::from_vec(vec![b'/', 0xff, b'l']);
        let status = ControlReply::Status(Status {
            pid: 1,
            uptime_secs: 0,
            rss_bytes: None,
            stub_memo_size: 0,
            sessions: Vec::new(),
            connected_clients: 0,
            log: Some(log.clone()),
            reconnects: 1,
        });
        let payload = to_payload(&status).unwrap();
        let ControlReply::Status(read) = from_payload(&payload).unwrap() else {
            panic!("another reply");
        };
        assert_eq!(read.log, Some(log));
        assert_eq!(read.reconnects, 1);
    }

    #[test]
    fn a_build_id_names_one_file() {
        assert_eq!(
            log_name("1.0+a-b.dist.store2"),
            "vlied-1.0+a-b.dist.store2.log"
        );
        assert_eq!(log_name("../a\\b"), "vlied-.._a_b.log");
    }

    #[test]
    fn a_payload_with_trailing_bytes_is_refused() {
        let mut payload = to_payload(&Outcome::Exited(1)).unwrap();
        payload.push(0);
        assert!(from_payload::<Outcome>(&payload).is_err());
    }

    #[test]
    fn request_id_validates_ascii_tokens_and_length() {
        let generated = RequestId::generate();
        assert_eq!(RequestId::parse(generated.as_str()), Some(generated));
        assert!(RequestId::parse("").is_none());
        assert!(RequestId::parse("has space").is_none());
        assert!(RequestId::parse("has\nnewline").is_none());
        assert!(RequestId::parse(&"a".repeat(MAX_REQUEST_ID_LEN + 1)).is_none());
        assert!(RequestId::parse(&"a".repeat(MAX_REQUEST_ID_LEN)).is_some());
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

    #[test]
    fn token_precedence_prefers_flag_then_token_file_var_then_token_var() {
        let dir = tempfile::tempdir().unwrap();
        let valid_file = dir.path().join("valid.token");
        let missing_file = dir.path().join("missing.token");
        std::fs::write(&valid_file, "secret-token\n").unwrap();

        // Explicit --token-file takes precedence over VLIE_DAEMON_TOKEN_FILE.
        let flag_wins = token_with(Some(&missing_file), |key| match key {
            TOKEN_FILE_VAR => Some(valid_file.as_os_str().to_owned()),
            TOKEN_VAR => Some(OsString::from("from-env-var")),
            _ => None,
        });
        assert!(flag_wins.is_err());

        // VLIE_DAEMON_TOKEN_FILE takes precedence over VLIE_DAEMON_TOKEN.
        let env_file_wins = token_with(None, |key| match key {
            TOKEN_FILE_VAR => Some(missing_file.as_os_str().to_owned()),
            TOKEN_VAR => Some(OsString::from("from-env-var")),
            _ => None,
        });
        assert!(env_file_wins.is_err());

        // Valid VLIE_DAEMON_TOKEN_FILE loads a token without VLIE_DAEMON_TOKEN.
        let from_env_file = token_with(None, |key| match key {
            TOKEN_FILE_VAR => Some(valid_file.as_os_str().to_owned()),
            _ => None,
        })
        .unwrap();
        assert!(from_env_file.is_some());

        // Empty VLIE_DAEMON_TOKEN_FILE falls back to VLIE_DAEMON_TOKEN.
        let from_env_var = token_with(None, |key| match key {
            TOKEN_FILE_VAR => Some(OsString::new()),
            TOKEN_VAR => Some(OsString::from("from-env-var")),
            _ => None,
        })
        .unwrap();
        assert!(from_env_var.is_some());
    }

    #[test]
    fn method_names_and_log_generations_round_trip() {
        for method in [Method::Command, Method::Lsp, Method::LspReconnect] {
            assert_eq!(Method::from_name(method.name()), Some(method));
            assert_eq!(method.is_lsp(), !matches!(method, Method::Command));
        }
        assert_eq!(Method::from_name("unknown"), None);

        let base = Path::new("/tmp/vlied.log");
        assert_eq!(log_generation(base, 0), PathBuf::from("/tmp/vlied.log"));
        assert_eq!(log_generation(base, 1), PathBuf::from("/tmp/vlied.log.1"));
        assert_eq!(log_generation(base, 2), PathBuf::from("/tmp/vlied.log.2"));

        let missing = tempfile::tempdir().unwrap().path().join("absent/vlied.log");
        assert!(share_log(&missing).unwrap().is_none());

        let Message::Progress { id, payload } = input_credit(INPUT_WINDOW).unwrap() else {
            panic!("expected progress message");
        };
        assert_eq!(id, CALL_ID);
        assert_eq!(from_payload::<usize>(&payload).unwrap(), INPUT_WINDOW);
    }
}
