// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Scripted responses at development-tool execution boundaries.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io;
use std::path::{Path, PathBuf};

/// Returns scripted outcomes and records each supplied request.
/// The test can assert its requests after the workflow completes.
pub struct ScriptedCalls<Request, Response> {
    calls: Vec<Request>,
    responses: VecDeque<Response>,
}

impl<Request, Response> ScriptedCalls<Request, Response> {
    /// Constructs a script in response order.
    pub fn new(responses: impl IntoIterator<Item = Response>) -> Self {
        Self {
            calls: Vec::new(),
            responses: responses.into_iter().collect(),
        }
    }

    /// Records a request and consumes the next response, if one is scripted.
    pub fn call(&mut self, request: Request) -> Option<Response> {
        self.calls.push(request);
        self.responses.pop_front()
    }

    /// Requests delivered so far, in order.
    pub fn calls(&self) -> &[Request] {
        &self.calls
    }
}

/// In-memory text sources and directory metadata for repository checkers.
#[derive(Default)]
pub struct MemoryTree {
    files: BTreeMap<PathBuf, String>,
    directories: BTreeSet<PathBuf>,
}

impl MemoryTree {
    /// Adds a directory and its ancestors.
    pub fn directory(&mut self, path: &Path) {
        self.directories
            .extend(path.ancestors().map(Path::to_owned));
    }

    /// Adds or replaces a text file, creating its parent directories.
    pub fn write(&mut self, path: &Path, text: impl Into<String>) {
        if let Some(parent) = path.parent() {
            self.directory(parent);
        }
        self.files.insert(path.to_owned(), text.into());
    }

    /// Removes a file, keeping its parent directories.
    pub fn remove(&mut self, path: &Path) -> bool {
        self.files.remove(path).is_some()
    }

    /// Reads a supplied text file or reports that it is absent.
    pub fn read(&self, path: &Path) -> io::Result<String> {
        self.files
            .get(path)
            .cloned()
            .ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    /// Whether a file was supplied.
    pub fn is_file(&self, path: &Path) -> bool {
        self.files.contains_key(path)
    }

    /// Lists the paths immediately below a directory and their directory flags.
    pub fn entries(&self, path: &Path) -> io::Result<Vec<(PathBuf, bool)>> {
        if !self.directories.contains(path) {
            return Err(io::ErrorKind::NotFound.into());
        }
        Ok(self
            .directories
            .iter()
            .filter(|entry| entry.parent() == Some(path))
            .map(|entry| (entry.clone(), true))
            .chain(
                self.files
                    .keys()
                    .filter(|entry| entry.parent() == Some(path))
                    .map(|entry| (entry.clone(), false)),
            )
            .collect())
    }
}

/// A process exit status for a scripted subprocess result.
/// The code has the same interpretation as a child returning that exit code.
pub fn exit_status(code: u8) -> std::process::ExitStatus {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt as _;
        std::process::ExitStatus::from_raw(i32::from(code) << 8)
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::ExitStatusExt as _;
        std::process::ExitStatus::from_raw(u32::from(code))
    }
}
