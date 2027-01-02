// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Port for spawning external helper processes such as JDK probes and build
//! tools so callers can substitute a deterministic fake in unit tests.

use std::ffi::OsString;
use std::io::{self, Write as _};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

/// One external command invocation described as owned data.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProcessRequest {
    /// Executable name or absolute path.
    pub program: PathBuf,
    /// Arguments passed to the executable in order.
    pub args: Vec<OsString>,
    /// Optional working directory for the child process.
    pub current_dir: Option<PathBuf>,
    /// Additional environment variables applied to the child process.
    pub envs: Vec<(OsString, OsString)>,
    /// Inherited environment variables to remove.
    pub removed_envs: Vec<OsString>,
}

impl ProcessRequest {
    /// Creates a request for `program` with no arguments or overrides.
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            current_dir: None,
            envs: Vec::new(),
            removed_envs: Vec::new(),
        }
    }

    /// Appends one command-line argument.
    pub fn arg(mut self, value: impl Into<OsString>) -> Self {
        self.args.push(value.into());
        self
    }

    /// Sets the child process working directory.
    pub fn current_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.current_dir = Some(dir.into());
        self
    }

    /// Sets one environment variable for the child process.
    pub fn env(mut self, key: impl Into<OsString>, value: impl Into<OsString>) -> Self {
        let key = key.into();
        self.removed_envs.retain(|removed| removed != &key);
        self.envs.push((key, value.into()));
        self
    }

    /// Removes an inherited environment variable from the child process.
    pub fn env_remove(mut self, key: impl Into<OsString>) -> Self {
        let key = key.into();
        self.envs.retain(|(existing, _)| existing != &key);
        self.removed_envs.push(key);
        self
    }

    /// Applies environment overrides after adapter-specific setup.
    pub fn apply_environment(&self, command: &mut Command) {
        for (key, value) in &self.envs {
            command.env(key, value);
        }
        for key in &self.removed_envs {
            command.env_remove(key);
        }
    }

    /// Builds the command described by this request.
    pub fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command.args(&self.args);
        if let Some(dir) = &self.current_dir {
            command.current_dir(dir);
        }
        self.apply_environment(&mut command);
        command
    }
}

/// Captured status and byte streams of a completed child process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessOutput {
    /// Whether the child exited with status zero.
    pub success: bool,
    /// Exit code reported by the operating system, or `None` when terminated by a signal.
    pub code: Option<i32>,
    /// Captured standard output bytes.
    pub stdout: Vec<u8>,
    /// Captured standard error bytes.
    pub stderr: Vec<u8>,
}

/// Port that runs an external process to completion and returns its output.
pub trait ProcessRunner: Send + Sync {
    /// Executes `request` and returns its captured output.
    ///
    /// # Errors
    ///
    /// Returns the operating-system error when the process cannot be spawned or awaited.
    fn output(&self, request: &ProcessRequest) -> std::io::Result<ProcessOutput>;

    /// Runs a process with piped input, collecting both output streams.
    ///
    /// # Errors
    /// Returns I/O failures, or Unsupported for adapters without input piping.
    fn output_with_input(
        &self,
        _request: &ProcessRequest,
        _input: &[u8],
    ) -> io::Result<ProcessOutput> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "process adapter does not support piped input",
        ))
    }
}

impl<T: ProcessRunner + ?Sized> ProcessRunner for &T {
    fn output(&self, request: &ProcessRequest) -> io::Result<ProcessOutput> {
        (*self).output(request)
    }

    fn output_with_input(
        &self,
        request: &ProcessRequest,
        input: &[u8],
    ) -> io::Result<ProcessOutput> {
        (*self).output_with_input(request, input)
    }
}

/// Operating-system adapter for [`ProcessRunner`] backed by [`std::process::Command`].
#[derive(Copy, Clone, Debug, Default)]
pub struct OsProcessRunner;

impl ProcessRunner for OsProcessRunner {
    fn output(&self, request: &ProcessRequest) -> std::io::Result<ProcessOutput> {
        request.command().output().map(ProcessOutput::from)
    }

    fn output_with_input(
        &self,
        request: &ProcessRequest,
        input: &[u8],
    ) -> io::Result<ProcessOutput> {
        let mut child = request
            .command()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("missing process input pipe"))?;
        std::thread::scope(|scope| {
            let writer = scope.spawn(move || stdin.write_all(input));
            let output = child.wait_with_output()?;
            let written = writer
                .join()
                .map_err(|_| io::Error::other("process input writer panicked"))?;
            // A failing child may close its input early. Return its captured
            // error instead of masking it with the resulting BrokenPipe.
            if let Err(error) = written
                && (output.status.success() || error.kind() != io::ErrorKind::BrokenPipe)
            {
                return Err(error);
            }
            Ok(ProcessOutput::from(output))
        })
    }
}

impl From<Output> for ProcessOutput {
    fn from(output: Output) -> Self {
        Self {
            success: output.status.success(),
            code: output.status.code(),
            stdout: output.stdout,
            stderr: output.stderr,
        }
    }
}
