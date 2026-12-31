// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Persistent reference javac processes. Each request creates its own compiler
//! context and file manager. Only absolute, tool-controlled paths are sent to
//! this pool; fixtures with arbitrary compiler options use their own cwd.

use std::ffi::OsString;
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use anyhow::{Context, Result, bail};
use parking_lot::Mutex;

use super::{EXPORTS, helper_failure};

/// Bound the lifetime of a JVM so compiler caches cannot grow indefinitely.
const MAX_REQUESTS: usize = 128;

pub(super) struct Compilers<'a> {
    java: &'a Path,
    helper: &'a Path,
    scratch: &'a Path,
    idle: Mutex<Vec<Worker>>,
}

impl<'a> Compilers<'a> {
    pub(super) fn new(java: &'a Path, helper: &'a Path, scratch: &'a Path) -> Self {
        Self {
            java,
            helper,
            scratch,
            idle: Mutex::default(),
        }
    }

    fn start(&self) -> Result<Worker> {
        let mut command = Command::new(self.java);
        command.arg("-Xmx768m");
        for export in EXPORTS {
            command.arg("--add-exports").arg(export);
        }
        let mut child = command
            .current_dir(self.scratch)
            .arg(self.helper)
            .arg("--vlie-worker")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .context("starting a persistent javac helper")?;
        let input = child.stdin.take().context("javac worker has no input")?;
        let output = child.stdout.take().context("javac worker has no output")?;
        Ok(Worker {
            child,
            input,
            output: BufReader::new(output),
            requests: 0,
        })
    }

    /// Run diagnostics and type attribution in independent tasks on the same
    /// worker. A failed worker is dropped and never returned to the pool.
    pub(super) fn capture(
        &self,
        options: &[OsString],
        sources: &[PathBuf],
    ) -> Result<(String, String)> {
        let idle = self.idle.lock().pop();
        let mut worker = match idle {
            Some(worker) => worker,
            None => self.start()?,
        };
        let mut args = options.to_vec();
        args.push("--".into());
        args.extend(sources.iter().map(|path| path.as_os_str().to_os_string()));
        let (diagnostics, stderr) = worker.request(&args)?;
        if let Some(reason) = helper_failure(&diagnostics, &stderr) {
            bail!(reason);
        }
        args.insert(0, "--vlie-types-only".into());
        let (types, _) = worker.request(&args)?;
        if worker.requests < MAX_REQUESTS {
            self.idle.lock().push(worker);
        }
        Ok((diagnostics, types))
    }
}

struct Worker {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    requests: usize,
}

impl Worker {
    /// Runs one task and returns what it printed on stdout and on stderr.
    fn request(&mut self, args: &[OsString]) -> Result<(String, String)> {
        self.input
            .write_all(&u32::try_from(args.len())?.to_be_bytes())?;
        for arg in args {
            let bytes = arg
                .to_str()
                .context("javac worker argument is not UTF-8")?
                .as_bytes();
            self.input
                .write_all(&u32::try_from(bytes.len())?.to_be_bytes())?;
            self.input.write_all(bytes)?;
        }
        self.input.flush()?;
        let mut status = [0];
        self.output
            .read_exact(&mut status)
            .context("javac worker stopped before its reply")?;
        let stdout = read_text(&mut self.output)?;
        let stderr = read_text(&mut self.output)?;
        self.requests += 1;
        if status[0] != 1 {
            bail!("javac worker failed: {}", stderr.trim());
        }
        Ok((stdout, stderr))
    }
}

fn read_text(input: &mut impl Read) -> Result<String> {
    let mut length = [0; 4];
    input.read_exact(&mut length)?;
    let mut bytes = vec![0; u32::from_be_bytes(length) as usize];
    input.read_exact(&mut bytes)?;
    String::from_utf8(bytes).context("javac worker response is not UTF-8")
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
    }
}
