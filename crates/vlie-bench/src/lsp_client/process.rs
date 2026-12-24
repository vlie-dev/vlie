// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The benchmark client's ownership of a child language server.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde_json::Value;

use super::{Client, Responder, WaitError};

impl Client {
    /// Start `command` and talk to it over its standard streams, writing its
    /// error output to `stderr` when one is given.
    pub(crate) fn spawn(
        mut command: Command,
        stderr: Option<&Path>,
        responder: Responder,
    ) -> Result<Self> {
        let errors = match stderr {
            Some(path) => Stdio::from(
                std::fs::File::create(path)
                    .with_context(|| format!("creating {}", path.display()))?,
            ),
            None => Stdio::null(),
        };
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(errors)
            .spawn()
            .with_context(|| format!("starting {:?}", command.get_program()))?;
        let stdin = child.stdin.take().context("the server's stdin")?;
        let stdout = child.stdout.take().context("the server's stdout")?;
        let mut client = Self::over(stdout, stdin, responder);
        client.child = Some(child);
        Ok(client)
    }

    /// Start `command`, which connects back to `listener`, and talk to it over
    /// the accepted socket (REQ-3977). Waits up to `timeout` for the
    /// connection.
    pub(crate) fn spawn_socket(
        mut command: Command,
        stderr: Option<&Path>,
        listener: std::net::TcpListener,
        timeout: Duration,
        responder: Responder,
    ) -> Result<Self> {
        let errors = match stderr {
            Some(path) => Stdio::from(
                std::fs::File::create(path)
                    .with_context(|| format!("creating {}", path.display()))?,
            ),
            None => Stdio::null(),
        };
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(errors)
            .spawn()
            .with_context(|| format!("starting {:?}", command.get_program()))?;
        listener.set_nonblocking(true)?;
        let deadline = Instant::now() + timeout;
        let stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    if Instant::now() > deadline || child.try_wait()?.is_some() {
                        let _ = child.kill();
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
        client.child = Some(child);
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
        let Some(child) = self.child.as_mut() else {
            return Ok(());
        };
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if let Some(status) = child.try_wait()? {
                anyhow::ensure!(status.success(), "LSP server exited with {status}");
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        anyhow::bail!("LSP server did not exit after shutdown");
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        if let Some(child) = &mut self.child {
            if matches!(child.try_wait(), Ok(Some(_))) {
                return;
            }
            let _ = child.kill();
            let _ = child.wait();
        }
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
        client.child = Some(Command::new("sh").args(["-c", "exit 7"]).spawn().unwrap());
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
}
