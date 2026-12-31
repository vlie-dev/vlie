// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The benchmark client's ownership of a child language server.

use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde_json::Value;
use sysinfo::{Pid, ProcessRefreshKind, RefreshKind, Signal, System};

use super::tree::{Tree, refresh};
use super::{Client, Responder, WaitError};

/// A server's process, which ends with everything it started when this is
/// dropped.
pub(super) struct Server {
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

    pub(super) fn id(&self) -> u32 {
        self.child.id()
    }

    /// The instant before the process was spawned.
    pub(super) fn started(&self) -> Instant {
        self.started
    }

    /// The process's exit status, once it has exited.
    pub(super) fn status(&mut self) -> std::io::Result<Option<ExitStatus>> {
        self.child.try_wait()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // Once the process has exited and was waited for, its number can be
        // another process's.
        if !matches!(self.status(), Ok(Some(_))) {
            end_tree(&mut self.child);
            let _ = self.child.wait();
        }
    }
}

/// How often [`end_tree`] looks for processes it hasn't seen yet, for each
/// signal: a tree that keeps growing can't hold the benchmark up.
const LOOKS: usize = 8;

/// End `child`, which wasn't waited for yet, and every process it started,
/// directly or not.
///
/// The tree is stopped before it is killed, because what a process started
/// gets another parent as soon as it ends and can't be found from it any
/// more. Each signal goes to a process that has the number and the start
/// time it was found with. A process whose own parent had already exited
/// isn't found, and Windows has no stop signal, so there one started between
/// the look and the kill is found only while its parent's number is unused.
fn end_tree(child: &mut Child) {
    let root = Pid::from_u32(child.id());
    if let Ok(mut system) = System::new_with_specifics(RefreshKind::nothing()) {
        let mut tree = None;
        for signal in [Signal::Stop, Signal::Kill] {
            let mut everything = signal == Signal::Kill;
            for _ in 0..LOOKS {
                let running = refresh(&mut system, ProcessRefreshKind::nothing());
                let mut new = Vec::new();
                if tree.is_none() {
                    // It wasn't waited for, so its number is still its own.
                    let start = running.iter().find(|p| p.pid == root).map(|p| p.start);
                    new.extend(start.map(|_| root));
                    tree = start.map(|start| Tree::new(root, start));
                }
                let Some(tree) = &mut tree else {
                    break;
                };
                new.extend(tree.grow(&running));
                if new.is_empty() && !everything {
                    break;
                }
                for (pid, start) in tree.members() {
                    if (everything || new.contains(&pid))
                        && pid.as_u32() != std::process::id()
                        && let Some(process) = system.process(pid)
                        && process.start_time() == start
                    {
                        process.kill_with(signal);
                    }
                }
                everything = false;
            }
        }
    }
    let _ = child.kill();
}

impl Client {
    /// Start `command` and talk to it over its standard streams, writing its
    /// error output to `stderr` when one is given.
    pub(crate) fn spawn(
        command: Command,
        stderr: Option<&Path>,
        responder: Responder,
    ) -> Result<Self> {
        let mut server = Server::start(command, Stdio::piped(), Stdio::piped(), stderr)?;
        let stdin = server.child.stdin.take().context("the server's stdin")?;
        let stdout = server.child.stdout.take().context("the server's stdout")?;
        let mut client = Self::over(stdout, stdin, responder);
        client.server = Some(server);
        Ok(client)
    }

    /// Start `command`, which connects back to `listener`, and talk to it over
    /// the accepted socket (REQ-3977). Waits up to `timeout` for the
    /// connection, and ends the server when it doesn't come.
    pub(crate) fn spawn_socket(
        command: Command,
        stderr: Option<&Path>,
        listener: std::net::TcpListener,
        timeout: Duration,
        responder: Responder,
    ) -> Result<Self> {
        listener.set_nonblocking(true)?;
        let mut server = Server::start(command, Stdio::null(), Stdio::null(), stderr)?;
        let deadline = Instant::now() + timeout;
        let stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    if server.status()?.is_some() {
                        return Err(WaitError::Exited.into());
                    }
                    if Instant::now() > deadline {
                        return Err(WaitError::Timeout.into());
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(e) => return Err(e.into()),
            }
        };
        // The client takes one connection, so stop listening once it is made.
        drop(listener);
        stream.set_nonblocking(false)?;
        stream.set_nodelay(true)?;
        let mut client = Self::over(stream.try_clone()?, stream, responder);
        client.server = Some(server);
        Ok(client)
    }

    /// Ask the server to shut down and exit, and wait up to ten seconds for
    /// its process to end before killing it.
    pub(crate) fn finish(mut self) {
        let timeout = Duration::from_secs(10);
        let _ = self.request("shutdown", Value::Null, timeout);
        let _ = self.notify("exit", Value::Null);
        let _ = self.wait_for_exit(timeout);
    }

    /// Validate the shutdown response and process exit for a gating run.
    pub(crate) fn finish_checked(mut self, timeout: Duration) -> Result<()> {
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
        while Instant::now() < deadline {
            if let Some(status) = server.status()? {
                anyhow::ensure!(status.success(), "LSP server exited with {status}");
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        anyhow::bail!("LSP server did not exit after shutdown");
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufReader, Write};
    use std::thread;

    use serde_json::json;

    use super::*;
    use crate::lsp_client::tests::{connected, frame, read_frame};

    #[test]
    fn finish_checked_reports_a_shutdown_error() {
        let (client, server) = connected();
        let worker = thread::spawn(move || {
            let mut input = BufReader::new(server);
            let request = read_frame(&mut input).unwrap();
            assert_eq!(request["method"], "shutdown");
            let response = json!({
                "jsonrpc": "2.0",
                "id": request["id"],
                "error": {"code": -32603, "message": "shutdown rejected"}
            });
            input.get_mut().write_all(&frame(&response)).unwrap();
        });
        let error = client.finish_checked(Duration::from_secs(2)).unwrap_err();
        worker.join().unwrap();
        assert!(error.to_string().contains("LSP shutdown failed"));
        assert!(error.to_string().contains("shutdown rejected"));
    }

    #[cfg(unix)]
    #[test]
    fn finish_checked_reports_a_nonzero_exit_after_shutdown() {
        let (mut client, server) = connected();
        let mut command = Command::new("sh");
        command.args(["-c", "exit 7"]);
        client.server =
            Some(Server::start(command, Stdio::null(), Stdio::null(), None).unwrap());
        let worker = thread::spawn(move || {
            let mut input = BufReader::new(server);
            let request = read_frame(&mut input).unwrap();
            assert_eq!(request["method"], "shutdown");
            let response = json!({"jsonrpc": "2.0", "id": request["id"], "result": null});
            input.get_mut().write_all(&frame(&response)).unwrap();
            assert_eq!(read_frame(&mut input).unwrap()["method"], "exit");
        });
        let error = client.finish_checked(Duration::from_secs(2)).unwrap_err();
        worker.join().unwrap();
        assert!(
            error
                .to_string()
                .contains("LSP server exited with exit status: 7")
        );
    }

    /// Whether `pid` runs: a process that ended and wasn't waited for yet
    /// doesn't.
    #[cfg(unix)]
    fn runs(pid: u32) -> bool {
        use sysinfo::{ProcessStatus, ProcessesToUpdate};
        let pid = Pid::from_u32(pid);
        let mut system = System::new().unwrap();
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[pid]),
            true,
            ProcessRefreshKind::nothing().without_tasks(),
        );
        system
            .process(pid)
            .is_some_and(|p| !matches!(p.status(), ProcessStatus::Zombie | ProcessStatus::Dead))
    }

    /// The number a stub writes to `path` once it has started its child.
    #[cfg(unix)]
    fn written_pid(path: &Path) -> u32 {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let text = std::fs::read_to_string(path).unwrap_or_default();
            if let Some(pid) = text.strip_suffix('\n') {
                return pid.parse().unwrap();
            }
            assert!(Instant::now() < deadline, "the stub wrote no process id");
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[cfg(unix)]
    fn assert_ends(pid: u32) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while runs(pid) {
            if Instant::now() > deadline {
                let _ = Command::new("kill").arg(pid.to_string()).status();
                panic!("process {pid} still runs");
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// A launcher script keeps the real server as its child, which has to
    /// end with it.
    #[cfg(unix)]
    #[test]
    fn a_dropped_client_ends_what_its_server_started() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("pid");
        let mut command = Command::new("sh");
        command
            .args(["-c", "sleep 60 & echo $! > \"$0\"; wait"])
            .arg(&file);
        let client = Client::spawn(command, None, Box::new(|_| Value::Null)).unwrap();
        let grandchild = written_pid(&file);
        drop(client);
        assert_ends(grandchild);
    }

    /// The one a launcher's child started ends too, and what this process
    /// started beside the server goes on.
    #[cfg(unix)]
    #[test]
    fn ending_a_server_reaches_every_level_of_its_tree_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("pid");
        let mut beside = Command::new("sleep").arg("60").spawn().unwrap();
        let mut command = Command::new("sh");
        command
            .args([
                "-c",
                "sh -c 'sleep 60 & echo $! > \"$0\"; wait' \"$0\" & wait",
            ])
            .arg(&file);
        let client = Client::spawn(command, None, Box::new(|_| Value::Null)).unwrap();
        let grandchild = written_pid(&file);
        drop(client);
        assert_ends(grandchild);
        let untouched = beside.try_wait().unwrap().is_none();
        beside.kill().unwrap();
        beside.wait().unwrap();
        assert!(untouched, "a process beside the server was ended");
    }

    /// A server that never connects because it ended is a crash, not a slow
    /// start.
    #[cfg(unix)]
    #[test]
    fn a_server_that_ends_before_it_connects_reports_exited() {
        let mut command = Command::new("sh");
        command.args(["-c", "exit 1"]);
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let error = Client::spawn_socket(
            command,
            None,
            listener,
            Duration::from_secs(10),
            Box::new(|_| Value::Null),
        )
        .err()
        .unwrap();
        assert_eq!(error.downcast_ref::<WaitError>(), Some(&WaitError::Exited));
    }

    /// The wait for a connection that never comes ends the server.
    #[cfg(unix)]
    #[test]
    fn a_server_that_never_connects_is_ended() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("pid");
        let mut command = Command::new("sh");
        command
            .args(["-c", "sleep 60 & echo $! > \"$0\"; wait"])
            .arg(&file);
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let error = Client::spawn_socket(
            command,
            None,
            listener,
            Duration::from_secs(2),
            Box::new(|_| Value::Null),
        )
        .err()
        .unwrap();
        assert_eq!(error.downcast_ref::<WaitError>(), Some(&WaitError::Timeout));
        assert_ends(written_pid(&file));
    }
}
