// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Session and process stderr sinks and daemon panic records.

use std::io;
use std::panic::Location;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use parking_lot::Mutex;
use vlie_common::context::Context;

/// Which session of a process the work on a thread belongs to, and where that
/// session's stderr lines go. A process that serves one session needs none.
///
/// It is the thread's [`Context`], so work the session hands to other threads
/// stays its own.
#[derive(Clone)]
pub struct Scope(Arc<ScopedStderr>);

struct ScopedStderr {
    writer: Mutex<Box<dyn io::Write + Send>>,
    command: bool,
    origin: Origin,
    request_id: Option<Arc<str>>,
}

/// What the work of a session is for, as its records name it.
struct Origin {
    request: &'static str,
    workspaces: Mutex<Vec<PathBuf>>,
}

impl Origin {
    fn new(request: &'static str, workspaces: Vec<PathBuf>) -> Self {
        Self {
            request,
            workspaces: Mutex::new(workspaces),
        }
    }
}

/// The origin of a process that serves one session and has no scope.
static PROCESS_ORIGIN: OnceLock<Origin> = OnceLock::new();

/// Name what this process serves, as a daemon's worker does.
pub fn set_process_origin(request: &'static str, workspace: PathBuf) {
    // A process is started for one call, so the first name stands.
    drop(PROCESS_ORIGIN.set(Origin::new(request, vec![workspace])));
}

/// Calls `use_origin` with the origin of the calling thread's work.
fn with_origin<R>(use_origin: impl FnOnce(Option<&Origin>) -> R) -> R {
    match Scope::current() {
        Some(scope) => use_origin(Some(&scope.0.origin)),
        None => use_origin(PROCESS_ORIGIN.get()),
    }
}

/// Take `roots` as the workspaces of the calling thread's session.
pub(crate) fn report_workspaces(roots: &[PathBuf]) {
    with_origin(|origin| {
        if let Some(origin) = origin {
            *origin.workspaces.lock() = roots.to_vec();
        }
    });
}

/// The target of the events a daemon's log keeps whatever the filter says,
/// and that go nowhere else.
pub const RECORD_TARGET: &str = "vlied::daemon::record";

/// Record a panic of the calling thread's work, as the handler of `method`
/// or at `location`, without its message.
pub(crate) fn record_panic(method: Option<&str>, location: Option<&Location<'_>>) {
    with_origin(|origin| {
        let workspace = origin.map(|origin| {
            let roots = origin.workspaces.lock();
            let roots: Vec<_> = roots
                .iter()
                .map(|root| root.display().to_string())
                .collect();
            roots.join(", ")
        });
        let workspace = workspace.as_deref().filter(|roots| !roots.is_empty());
        let request = method.or(origin.map(|origin| origin.request));
        let location = location.map(ToString::to_string);
        tracing::error!(
            target: RECORD_TARGET,
            workspace = workspace.unwrap_or("none"),
            request = request.unwrap_or("none"),
            location = location.as_deref().unwrap_or("unknown"),
            "a panic"
        );
    });
}

/// Record every panic of this process from now on with the workspace and the
/// request it happened in, then run the hook installed before. A daemon and
/// its workers call this once, after [`super::log_panics`] if they serve sessions.
pub fn record_panics() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if !info.payload().is::<salsa::Cancelled>() {
            record_panic(None, info.location());
        }
        previous(info);
    }));
}

/// The process-wide log: the sink [`set_process_log`] installed, or stderr.
#[derive(Copy, Clone, Debug)]
pub struct ProcessLog;

static PROCESS_LOG: OnceLock<Mutex<Box<dyn io::Write + Send>>> = OnceLock::new();

/// Send what belongs to no session to `log` in place of stderr.
pub fn set_process_log(log: impl io::Write + Send + 'static) {
    // One process has one log, so the first stands.
    drop(PROCESS_LOG.set(Mutex::new(Box::new(log))));
}

impl io::Write for ProcessLog {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match PROCESS_LOG.get() {
            Some(log) => log.lock().write(bytes),
            None => io::stderr().write(bytes),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match PROCESS_LOG.get() {
            Some(log) => log.lock().flush(),
            None => io::stderr().flush(),
        }
    }
}

impl Scope {
    /// A new session's scope, whose log lines go to `stderr` in place of the
    /// process's.
    pub fn new(stderr: impl io::Write + Send + 'static) -> Self {
        Self(Arc::new(ScopedStderr {
            writer: Mutex::new(Box::new(stderr)),
            command: false,
            origin: Origin::new("lsp", Vec::new()),
            request_id: None,
        }))
    }

    /// A new session's scope carrying the daemon request's correlation ID.
    pub fn with_request_id(
        stderr: impl io::Write + Send + 'static,
        request_id: impl Into<Arc<str>>,
    ) -> Self {
        Self(Arc::new(ScopedStderr {
            writer: Mutex::new(Box::new(stderr)),
            command: false,
            origin: Origin::new("lsp", Vec::new()),
            request_id: Some(request_id.into()),
        }))
    }

    /// A finite CLI call uses its own stderr and the CLI's reporting filter.
    pub fn for_command(
        stderr: impl io::Write + Send + 'static,
        request: &'static str,
        workspace: PathBuf,
    ) -> Self {
        Self(Arc::new(ScopedStderr {
            writer: Mutex::new(Box::new(stderr)),
            command: true,
            origin: Origin::new(request, vec![workspace]),
            request_id: None,
        }))
    }

    /// A finite CLI call scope carrying the daemon request's correlation ID.
    pub fn for_command_with_request_id(
        stderr: impl io::Write + Send + 'static,
        request: &'static str,
        workspace: PathBuf,
        request_id: impl Into<Arc<str>>,
    ) -> Self {
        Self(Arc::new(ScopedStderr {
            writer: Mutex::new(Box::new(stderr)),
            command: true,
            origin: Origin::new(request, vec![workspace]),
            request_id: Some(request_id.into()),
        }))
    }

    /// Whether this thread works for a finite CLI command.
    pub fn is_command() -> bool {
        Self::current().is_some_and(|scope| scope.0.command)
    }

    /// The daemon request correlation ID of the calling thread's session, if any.
    #[must_use]
    pub fn current_request_id() -> Option<Arc<str>> {
        Self::current().and_then(|scope| scope.0.request_id.clone())
    }

    /// The scope of the calling thread.
    pub(super) fn current() -> Option<Self> {
        vlie_common::context::current()?.get().map(Self)
    }

    /// Whether both are the scope of one session.
    pub(super) fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// The context of the threads that work for this session.
    #[must_use]
    pub fn context(&self) -> Context {
        Context::new(Arc::clone(&self.0))
    }
}

/// The stderr of the session the calling thread works for, or the process's
/// for a thread without one.
#[derive(Copy, Clone, Debug)]
pub struct Stderr;

impl io::Write for Stderr {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match Scope::current() {
            Some(scope) => scope.0.writer.lock().write(bytes),
            None => ProcessLog.write(bytes),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match Scope::current() {
            Some(scope) => scope.0.writer.lock().flush(),
            None => ProcessLog.flush(),
        }
    }
}

