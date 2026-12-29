// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Every surface of one `vlie` installation on one workspace, with a daemon
//! of the test's own.

use std::fs::File;
use std::io::{Read, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::lsp::{SESSION_BOUND, wait_within};
use crate::{LspClient, McpClient, RuntimeDir, daemon_log};

/// How long the daemon outlives its clients, far longer than a scenario.
const IDLE_SECS: &str = "600";

/// Warnings, and each call the daemon runs, for [`EndToEnd::calls_run`].
const LOG_FILTER: &str = "warn,vlied::daemon=debug";

/// One workspace and the clients that reach it. Declare it before the clients
/// it starts, so they end first; dropping it stops its daemon.
pub struct EndToEnd {
    vlie: PathBuf,
    runtime: RuntimeDir,
    project: tempfile::TempDir,
    root: PathBuf,
}

impl EndToEnd {
    /// A workspace holding `files`, each a path below its root and a text, for
    /// the `vlie` binary at `vlie`, which has its `vlied` beside it.
    ///
    /// # Panics
    ///
    /// Panics when the workspace can't be written.
    #[must_use]
    pub fn new(vlie: impl Into<PathBuf>, files: &[(&str, &str)]) -> Self {
        let project = tempfile::tempdir().expect("a project directory");
        let root = project.path().canonicalize().expect("the root resolves");
        // Windows resolves a path into its verbatim form, which no URI holds.
        let root = root
            .to_str()
            .and_then(|path| path.strip_prefix(r"\\?\"))
            .map_or_else(|| root.clone(), PathBuf::from);
        let workspace = Self {
            vlie: vlie.into(),
            runtime: RuntimeDir::new(),
            project,
            root,
        };
        for (path, text) in files {
            workspace.write(path, text);
        }
        workspace
    }

    /// The workspace root, free of links.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Writes `text` to `path` below the root.
    ///
    /// # Panics
    ///
    /// Panics when the file can't be written.
    pub fn write(&self, path: &str, text: &str) {
        let path = self.project.path().join(path);
        let parent = path.parent().expect("a file has a parent");
        std::fs::create_dir_all(parent)
            .and_then(|()| std::fs::write(&path, text))
            .expect("the workspace is writable");
    }

    /// Holds back the workspace's usage collection until the file is dropped
    /// ([`RuntimeDir::hold_usage_collection`]).
    #[must_use]
    pub fn hold_usage_collection(&self) -> File {
        self.runtime.hold_usage_collection(&self.root)
    }

    /// `vlie` in this workspace's environment.
    #[must_use]
    pub fn vlie(&self) -> Command {
        let mut command = Command::new(&self.vlie);
        self.runtime.configure(&mut command);
        command
            .env("VLIE_DAEMON_IDLE_SECS", IDLE_SECS)
            .env("VLIE_LOG", LOG_FILTER);
        command
    }

    /// An editor attached to the workspace, initialized.
    #[must_use]
    pub fn editor(&self) -> LspClient {
        let mut editor = LspClient::start(self.vlie());
        editor.initialize(&self.root, &Value::Null);
        editor
    }

    /// An agent attached to the workspace.
    #[must_use]
    pub fn agent(&self) -> McpClient {
        McpClient::start(self.vlie(), &self.root)
    }

    /// The directory that holds this workspace's daemon, which
    /// `VLIE_DAEMON_DIR` names.
    #[must_use]
    pub fn daemon_directory(&self) -> &Path {
        self.runtime.path()
    }

    /// Runs `vlie` with `args` and the workspace root as its last argument.
    ///
    /// # Panics
    ///
    /// Panics when it can't be run, or runs past [`SESSION_BOUND`].
    #[must_use]
    pub fn run_on_root(&self, args: &[&str]) -> Output {
        self.start_on_root(args).output()
    }

    /// Starts what [`run_on_root`](Self::run_on_root) runs, without waiting
    /// for it.
    ///
    /// # Panics
    ///
    /// Panics when it can't be started.
    #[must_use]
    pub fn start_on_root(&self, args: &[&str]) -> Running {
        Running::start(self.vlie().args(args).arg(&self.root))
    }

    /// How many calls the daemon has started to run, by its log.
    #[must_use]
    pub fn calls_run(&self) -> usize {
        self.logged(" runs a ")
    }

    /// How often the daemon's log holds `text`.
    #[must_use]
    pub fn logged(&self, text: &str) -> usize {
        daemon_log::count(&self.log_directory(), text)
    }

    /// Where the daemon keeps its log.
    fn log_directory(&self) -> PathBuf {
        self.runtime.path().join("vlie")
    }

    /// The workspace sessions the daemon holds, as `vlie daemon list` prints
    /// them.
    ///
    /// # Panics
    ///
    /// Panics when `vlie daemon list` exits with a non-zero status or prints
    /// no valid JSON within [`SESSION_BOUND`].
    #[must_use]
    pub fn sessions(&self) -> Value {
        let output =
            Running::start(self.vlie().args(["daemon", "list", "--format", "json"])).output();
        assert!(
            output.status.success(),
            "daemon list failed ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).expect("daemon list prints JSON")
    }
}

impl Drop for EndToEnd {
    fn drop(&mut self) {
        // The log goes with the runtime directory, and says what the daemon
        // was doing when a scenario failed.
        if std::thread::panicking() {
            let root = self.root.display();
            let _ = writeln!(
                std::io::stderr(),
                "the log of the daemon for {root}:\n{}",
                daemon_log::dump(&self.log_directory())
            );
        }
        // Best effort, and no panic while a test already unwinds: without a
        // daemon there is nothing to stop.
        let Ok(mut stop) = self
            .vlie()
            .args(["daemon", "stop"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            return;
        };
        let deadline = Instant::now() + SESSION_BOUND;
        while matches!(stop.try_wait(), Ok(None)) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = stop.kill();
        let _ = stop.wait();
    }
}

/// A command that runs, its output collected as it comes so it never blocks
/// on a full pipe. Dropping it kills it.
pub struct Running {
    child: Child,
    stdout: Option<JoinHandle<Vec<u8>>>,
    stderr: Option<JoinHandle<Vec<u8>>>,
}

impl Running {
    fn start(command: &mut Command) -> Self {
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("vlie starts");
        let stdout = child.stdout.take().map(collect);
        let stderr = child.stderr.take().map(collect);
        Self {
            child,
            stdout,
            stderr,
        }
    }

    /// Whether the command has ended.
    ///
    /// # Panics
    ///
    /// Panics when the process can't be asked.
    #[must_use]
    pub fn has_exited(&mut self) -> bool {
        let status = self.child.try_wait().expect("the child can be polled");
        status.is_some()
    }

    /// Waits for the command to end.
    ///
    /// # Panics
    ///
    /// Panics when it runs past [`SESSION_BOUND`].
    #[must_use]
    pub fn output(mut self) -> Output {
        let status = wait_within(&mut self.child, SESSION_BOUND, "vlie still runs");
        let read = |reader: Option<JoinHandle<Vec<u8>>>| {
            reader
                .and_then(|reader| reader.join().ok())
                .expect("the output is read")
        };
        Output {
            status,
            stdout: read(self.stdout.take()),
            stderr: read(self.stderr.take()),
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // Neither fails in a way a test can use: the process may be gone.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn collect(mut pipe: impl Read + Send + 'static) -> JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        // What a killed process had written is all there is to read.
        let _ = pipe.read_to_end(&mut bytes);
        bytes
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Makes [`failing_scenario`] fail.
    const FAIL_VAR: &str = "VLIE_TEST_FAILING_SCENARIO";

    /// The scenario [`a_failed_scenario_prints_its_daemons_log`] runs in a
    /// process of its own. It does nothing in a run of the tests.
    #[test]
    fn failing_scenario() {
        if std::env::var_os(FAIL_VAR).is_none() {
            return;
        }
        // No `vlie` is there, so nothing is left to stop.
        let workspace = EndToEnd::new("no-such-vlie", &[]);
        let logs = workspace.log_directory();
        std::fs::create_dir_all(&logs).unwrap();
        std::fs::write(logs.join("vlied-x.log.1"), "rotated\n").unwrap();
        std::fs::write(logs.join("vlied-x.log"), b"current \xff\n").unwrap();
        panic!("the scenario fails");
    }

    #[test]
    fn a_failed_scenario_prints_its_daemons_log() {
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "end_to_end::tests::failing_scenario"])
            .env(FAIL_VAR, "1")
            .output()
            .unwrap();
        assert!(!output.status.success(), "{output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        let rotated = stderr.find("vlied-x.log.1\nrotated\n");
        let current = stderr.find("vlied-x.log\ncurrent \u{fffd}\n");
        assert!(rotated.is_some() && rotated < current, "{stderr}");
    }

    #[cfg(unix)]
    #[test]
    fn sessions_panics_with_stderr_when_command_exits_non_zero() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = tempfile::tempdir().unwrap();
        let stub = dir.path().join("vlie-stub");
        std::fs::write(&stub, "#!/bin/sh\necho 'boom on stderr' >&2\nexit 2\n").unwrap();
        std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();
        let workspace = EndToEnd::new(&stub, &[]);
        let panic = std::panic::catch_unwind(|| workspace.sessions())
            .expect_err("failing daemon list must panic");
        let msg = panic
            .downcast_ref::<String>()
            .map(String::as_str)
            .unwrap_or_default();
        assert!(msg.contains("daemon list failed"), "{msg}");
        assert!(msg.contains("boom on stderr"), "{msg}");
    }
}
