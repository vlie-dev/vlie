// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! External command execution for release workflows.

use std::io::Read;
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, ensure};

use super::wait_until;
use vlie_xtask_core::process::receive_until;

/// Executes commands after the caller has chosen arguments, environment,
/// working directory and deadline.
pub trait Commands {
    /// Runs a command with its usual streams and returns its exit status.
    ///
    /// # Errors
    ///
    /// Starting, waiting, or enforcing the deadline fails.
    fn status(&mut self, command: &mut Command, timeout: Option<Duration>) -> Result<ExitStatus>;

    /// Captures a command's stdout and stderr.
    ///
    /// # Errors
    ///
    /// Starting, reading, waiting, or enforcing the deadline fails.
    fn output(&mut self, command: &mut Command, timeout: Option<Duration>) -> Result<Output>;
}

/// The real subprocess adapter.
pub struct SystemCommands;

impl Commands for SystemCommands {
    fn status(&mut self, command: &mut Command, timeout: Option<Duration>) -> Result<ExitStatus> {
        if let Some(timeout) = timeout {
            let deadline = command_deadline(timeout)?;
            let mut child = command.spawn()?;
            wait_child(&mut child, deadline)
        } else {
            Ok(command.status()?)
        }
    }

    fn output(&mut self, command: &mut Command, timeout: Option<Duration>) -> Result<Output> {
        let Some(timeout) = timeout else {
            return Ok(command.output()?);
        };
        let deadline = command_deadline(timeout)?;
        let mut child = command
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let stdout = child.stdout.take().context("missing stdout pipe")?;
        let stderr = child.stderr.take().context("missing stderr pipe")?;
        let out = read_pipe(stdout);
        let err = read_pipe(stderr);
        let status = wait_child(&mut child, deadline)?;
        let stdout = read_before(&out, deadline, "stdout")?;
        let stderr = read_before(&err, deadline, "stderr")?;
        Ok(Output {
            status,
            stdout,
            stderr,
        })
    }
}

fn command_deadline(timeout: Duration) -> Result<Instant> {
    Instant::now()
        .checked_add(timeout)
        .context("command timeout is out of range")
}

fn wait_child(child: &mut Child, deadline: Instant) -> Result<ExitStatus> {
    let result = wait_until(child, deadline);
    if result.is_err() {
        // A poll error may leave the child running. A deadline error from
        // wait_until already killed and reaped it.
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

fn read_pipe(mut pipe: impl Read + Send + 'static) -> Receiver<std::io::Result<Vec<u8>>> {
    let (send, receive) = mpsc::sync_channel(1);
    // A descendant can inherit the pipe after the process has ended. The
    // receiver has the same deadline as the process and never joins a reader
    // that has not finished.
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let result = pipe.read_to_end(&mut bytes).map(|_| bytes);
        let _ = send.send(result);
    });
    receive
}

fn read_before(
    pipe: &Receiver<std::io::Result<Vec<u8>>>,
    deadline: Instant,
    name: &str,
) -> Result<Vec<u8>> {
    let result =
        receive_until(pipe, deadline).map_err(|error| anyhow!("reading {name}: {error}"))?;
    Ok(result?)
}

/// Runs a command whose output goes to the log. The supplied name
/// identifies it without exposing secret command arguments.
///
/// # Errors
///
/// The invocation cannot run or exits unsuccessfully.
pub fn run(io: &mut impl Commands, name: &str, command: &mut Command) -> Result<()> {
    let status = io
        .status(command, None)
        .with_context(|| format!("running {name}"))?;
    ensure!(status.success(), "{name} failed: {status}");
    Ok(())
}

/// Captures a successful command's UTF-8 stdout without trailing whitespace,
/// leaving stderr visible to the caller.
///
/// # Errors
///
/// The invocation fails or its stdout is not UTF-8.
pub fn capture(io: &mut impl Commands, command: &mut Command) -> Result<String> {
    let name = command.get_program().to_string_lossy().into_owned();
    let output = io
        .output(command.stderr(Stdio::inherit()), None)
        .with_context(|| format!("running {name}"))?;
    ensure!(output.status.success(), "{name} failed: {}", output.status);
    let text = String::from_utf8(output.stdout)
        .with_context(|| format!("{name} printed no UTF-8 text"))?;
    Ok(text.trim_end().to_owned())
}
