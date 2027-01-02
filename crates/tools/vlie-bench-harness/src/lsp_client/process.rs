// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The benchmark client's ownership of a child language server.

use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde_json::Value;
use sysinfo::{Pid, ProcessRefreshKind, RefreshKind, Signal, System};

use super::tree::{Ending, Processes, Running, refresh};
use super::{Client, Responder, WaitError};

/// How a server's process ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exit {
    /// Whether it ended with status zero.
    pub success: bool,
    /// How it ended, such as `exit status: 7`.
    pub status: String,
}

/// The process of the server a client talks to.
pub trait ServerProcess: Send {
    /// Its process id.
    fn id(&self) -> u32;

    /// The instant before it was spawned.
    fn started(&self) -> Instant;

    /// How it ended, once it has.
    fn exit(&mut self) -> std::io::Result<Option<Exit>>;

    /// Wait up to `timeout` for the connection `accept` makes, which answers
    /// `WouldBlock` until the server has connected, and give up at once when
    /// the server has exited.
    ///
    /// # Errors
    /// Returns an error on timeout, process exit, or failed I/O.
    fn await_connection<T>(
        &mut self,
        timeout: Duration,
        mut accept: impl FnMut() -> std::io::Result<T>,
    ) -> Result<T>
    where
        Self: Sized,
    {
        let deadline = Instant::now() + timeout;
        loop {
            match accept() {
                Ok(connection) => return Ok(connection),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    if self.exit()?.is_some() {
                        return Err(WaitError::Exited.into());
                    }
                    if Instant::now() > deadline {
                        return Err(WaitError::Timeout.into());
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(e) => return Err(e.into()),
            }
        }
    }
}

/// A server's process, which ends with everything it started when this is
/// dropped.
struct Server {
    child: Child,
    started: Instant,
}

impl Server {
    /// Start `command` with its standard streams, writing its error output
    /// to `stderr` when one is given and nowhere otherwise, so no output
    /// ever waits for a reader.
    fn start(
        mut command: Command,
        input: Stdio,
        output: Stdio,
        stderr: Option<&Path>,
    ) -> Result<Self> {
        let errors = match stderr {
            Some(path) => Stdio::from(
                std::fs::File::create(path)
                    .with_context(|| format!("creating {}", path.display()))?,
            ),
            None => Stdio::null(),
        };
        command.stdin(input).stdout(output).stderr(errors);
        let started = Instant::now();
        let child = command
            .spawn()
            .with_context(|| format!("starting {:?}", command.get_program()))?;
        Ok(Self { child, started })
    }
}

impl ServerProcess for Server {
    fn id(&self) -> u32 {
        self.child.id()
    }

    fn started(&self) -> Instant {
        self.started
    }

    fn exit(&mut self) -> std::io::Result<Option<Exit>> {
        Ok(self.child.try_wait()?.map(|status| Exit {
            success: status.success(),
            status: status.to_string(),
        }))
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // Once the process has exited and was waited for, its number can be
        // another process's.
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            if let Ok(system) = System::new_with_specifics(RefreshKind::nothing()) {
                Machine(system).end_tree(
                    Pid::from_u32(self.child.id()),
                    Pid::from_u32(std::process::id()),
                );
            }
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// The processes of this machine.
struct Machine(System);

impl Processes for Machine {
    fn running(&mut self) -> Vec<Running> {
        refresh(&mut self.0, ProcessRefreshKind::nothing())
    }

    fn signal(&mut self, pid: Pid, start: u64, ending: Ending) {
        let signal = match ending {
            Ending::Stop => Signal::Stop,
            Ending::Kill => Signal::Kill,
        };
        if let Some(process) = self.0.process(pid)
            && process.start_time() == start
        {
            process.kill_with(signal);
        }
    }
}

impl Client {
    /// Start `command` and talk to it over its standard streams, writing its
    /// error output to `stderr` when one is given.
    pub fn spawn(command: Command, stderr: Option<&Path>, responder: Responder) -> Result<Self> {
        let mut server = Server::start(command, Stdio::piped(), Stdio::piped(), stderr)?;
        let stdin = server.child.stdin.take().context("the server's stdin")?;
        let stdout = server.child.stdout.take().context("the server's stdout")?;
        let client = Self::over(stdout, stdin, responder);
        Ok(client.with_server(server))
    }

    /// Start `command`, which connects back to `listener`, and talk to it over
    /// the accepted socket (REQ-3977). Waits up to `timeout` for the
    /// connection, and ends the server when it doesn't come.
    pub fn spawn_socket(
        command: Command,
        stderr: Option<&Path>,
        listener: std::net::TcpListener,
        timeout: Duration,
        responder: Responder,
    ) -> Result<Self> {
        listener.set_nonblocking(true)?;
        let mut server = Server::start(command, Stdio::null(), Stdio::null(), stderr)?;
        let (stream, _) = server.await_connection(timeout, || listener.accept())?;
        // The client takes one connection, so stop listening once it is made.
        drop(listener);
        stream.set_nonblocking(false)?;
        stream.set_nodelay(true)?;
        let client = Self::over(stream.try_clone()?, stream, responder);
        Ok(client.with_server(server))
    }

    /// The client of `server`'s streams: its process id, start and exit are
    /// the server's.
    pub fn with_server(mut self, server: impl ServerProcess + 'static) -> Self {
        self.server = Some(Box::new(server));
        self
    }

    /// Ask the server to shut down and exit, and wait up to ten seconds for
    /// its process to end before killing it.
    pub fn finish(mut self) {
        let timeout = Duration::from_secs(10);
        let _ = self.request("shutdown", Value::Null, timeout);
        let _ = self.notify("exit", Value::Null);
        let _ = self.wait_for_exit(timeout);
    }

    /// Validate the shutdown response and process exit for a gating run.
    pub fn finish_checked(mut self, timeout: Duration) -> Result<()> {
        self.request("shutdown", Value::Null, timeout)?
            .result
            .map_err(|error| anyhow::anyhow!("LSP shutdown failed: {error}"))?;
        self.notify("exit", Value::Null)?;
        self.wait_for_exit(timeout)
    }

    fn wait_for_exit(&mut self, timeout: Duration) -> Result<()> {
        let Some(server) = self.server.as_mut() else {
            return Ok(());
        };
        let deadline = Instant::now() + timeout;
        loop {
            // Read before the probe, so a server that exits during the last
            // pause still counts as exited.
            let late = Instant::now() >= deadline;
            if let Some(exit) = server.exit()? {
                anyhow::ensure!(exit.success, "LSP server exited with {}", exit.status);
                return Ok(());
            }
            anyhow::ensure!(!late, "LSP server did not exit after shutdown");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}
