// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Port for spawning external helper processes such as JDK probes and build
//! tools so callers can substitute a deterministic fake in unit tests.

use std::ffi::OsString;
use std::path::PathBuf;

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
}

impl ProcessRequest {
    /// Creates a request for `program` with no arguments or overrides.
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            current_dir: None,
            envs: Vec::new(),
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
        self.envs.push((key.into(), value.into()));
        self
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
}

/// Operating-system adapter for [`ProcessRunner`] backed by [`std::process::Command`].
#[derive(Copy, Clone, Debug, Default)]
pub struct OsProcessRunner;

impl ProcessRunner for OsProcessRunner {
    fn output(&self, request: &ProcessRequest) -> std::io::Result<ProcessOutput> {
        let mut command = std::process::Command::new(&request.program);
        command.args(&request.args);
        if let Some(dir) = &request.current_dir {
            command.current_dir(dir);
        }
        for (key, value) in &request.envs {
            command.env(key, value);
        }
        let output = command.output()?;
        Ok(ProcessOutput {
            success: output.status.success(),
            code: output.status.code(),
            stdout: output.stdout,
            stderr: output.stderr,
        })
    }
}
