// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Exercise a release binary's CLI analysis and LSP stdio transport.

use std::fs;
use std::io::{self, BufReader, Read, Seek, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, ExitCode, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use serde_json::{Map, Value, json};
use vlie_xtask_core::filesystem::{OsFiles, ReadFileSystem};

use super::commands::{Commands, SystemCommands};
use super::server::{Framing, Transport};
use super::{canonical_path, file_uri, private_directory, wait_until};
use vlie_xtask_core::process::receive_until;

const JAVA_FIXTURE: &str =
    include_str!("../../../../../tools/test-fixtures/release-smoke/JavaSmoke.java");
const KOTLIN_FIXTURE: &str =
    include_str!("../../../../../tools/test-fixtures/release-smoke/KotlinSmoke.kt");

const DOCUMENTS: &[(&str, &str, &str)] = &[
    ("JavaSmoke.java", "java", "J08001"),
    ("KotlinSmoke.kt", "kotlin", "K08001"),
];

const TIMEOUT: Duration = Duration::from_secs(60);
const MAX_DIAGNOSTIC_ATTEMPTS: usize = 5;
const SERVER_CANCELLED: i64 = -32802;

/// Arguments for `cargo xtask release-smoke`.
#[derive(Args)]
pub struct SmokeArgs {
    /// Path to the `vlie` executable to test.
    binary: std::path::PathBuf,
}

/// Exercises a release binary's CLI analysis and LSP stdio transport.
pub fn run(args: &SmokeArgs) -> Result<ExitCode> {
    match check(&args.binary) {
        Ok(()) => Ok(ExitCode::SUCCESS),
        Err(error) => {
            let _ = writeln!(std::io::stderr(), "Release smoke: {error:#}");
            Ok(ExitCode::FAILURE)
        }
    }
}

/// Checks the diagnostics of a client and its engine on the command line and
/// through the language server.
pub(super) fn check(binary: &Path) -> Result<()> {
    let binary = canonical_path(binary)?;
    let work_dir = tempfile::Builder::new()
        .prefix("vlie release smoke ")
        .tempdir()
        .context("creating temporary project directory")?;
    // A socket's path has little room, and macOS's own temporary directory
    // leaves too little.
    let daemon_dir = create_daemon_dir()?;
    let project = canonical_path(work_dir.path())?.join("project");
    write_fixture(&project)?;

    let result = (|| -> Result<()> {
        check_project_with(&mut SystemCommands, &binary, &project, daemon_dir.path())?;
        let _ = writeln!(
            std::io::stdout(),
            "Release smoke: Java and Kotlin CLI diagnostics passed"
        );
        let _ = io::stdout().flush();

        check_lsp(&binary, &project, daemon_dir.path())?;
        let _ = writeln!(
            std::io::stdout(),
            "Release smoke: LSP initialize, diagnostics, and shutdown passed"
        );
        let _ = io::stdout().flush();

        check_daemon(daemon_dir.path())?;
        let _ = writeln!(
            std::io::stdout(),
            "Release smoke: the daemon ran both and left"
        );
        Ok(())
    })();

    // Ignore cleanup errors on the daemon socket directory.
    let _ = daemon_dir.close();
    result
}

fn create_daemon_dir() -> Result<tempfile::TempDir> {
    #[cfg(not(windows))]
    {
        if let Ok(dir) = private_directory("vlie").tempdir_in("/tmp") {
            return Ok(dir);
        }
    }
    private_directory("vlie")
        .tempdir()
        .context("creating temporary daemon directory")
}

fn write_fixture(project: &Path) -> Result<()> {
    fs::create_dir_all(project)?;
    fs::write(project.join("JavaSmoke.java"), JAVA_FIXTURE)?;
    fs::write(project.join("KotlinSmoke.kt"), KOTLIN_FIXTURE)?;
    Ok(())
}

fn daemon_command(binary: &Path, project: &Path, daemon_dir: &Path) -> Command {
    let mut cmd = Command::new(binary);
    cmd.current_dir(project)
        .env_remove("VLIE_NO_DAEMON")
        .env_remove("VLIE_DAEMON_ENABLED")
        .env_remove("VLIE_DAEMON_ADDRESS")
        .env_remove("VLIE_DAEMON_ADDR")
        // The daemon leaves with its last client, so none outlives the smoke
        // test, and logs each call it runs.
        .env("VLIE_DAEMON_IDLE_TIMEOUT_SECS", "0")
        .env("VLIE_LOG", "warn,vlied::daemon=debug")
        .env("VLIE_DAEMON_DIR", daemon_dir);
    cmd
}

/// Runs the candidate CLI with the isolated daemon and requires exactly the
/// expected Java and Kotlin error diagnostics.
///
/// # Errors
///
/// The command fails, returns invalid diagnostics, or reports different errors.
pub fn check_project_with(
    io: &mut impl Commands,
    binary: &Path,
    project: &Path,
    daemon_dir: &Path,
) -> Result<()> {
    let mut command = daemon_command(binary, project, daemon_dir);
    command
        .args(["check", "--no-sync", "--format", "json", "--limit", "0"])
        .arg(project);
    let output = io
        .output(&mut command, Some(TIMEOUT))
        .with_context(|| format!("spawning {}", binary.display()))?;
    if output.status.code() != Some(1) {
        let code = output
            .status
            .code()
            .map_or_else(|| "signal".to_owned(), |c| c.to_string());
        bail!(
            "check exited {code}, expected 1\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let stdout_text = String::from_utf8(output.stdout).context("decoding check stdout as UTF-8")?;
    let mut errors = Vec::new();
    for line in stdout_text.lines() {
        let item: Value = serde_json::from_str(line)
            .with_context(|| format!("parsing check diagnostic JSON: {line}"))?;
        let obj = item
            .as_object()
            .with_context(|| format!("expected JSON object diagnostic, got {item}"))?;
        if obj.contains_key("skipped_extensions") {
            continue;
        }
        let severity = obj
            .get("severity")
            .and_then(Value::as_str)
            .with_context(|| format!("diagnostic missing severity: {item}"))?;
        if severity == "error" {
            let file = obj
                .get("file")
                .and_then(Value::as_str)
                .context("diagnostic missing file")?
                .to_owned();
            let code = obj
                .get("code")
                .and_then(Value::as_str)
                .context("diagnostic missing code")?
                .to_owned();
            errors.push((file, code));
        }
    }
    errors.sort();
    let expected: Vec<(String, String)> = DOCUMENTS
        .iter()
        .map(|&(name, _, code)| (name.to_owned(), code.to_owned()))
        .collect();
    if errors != expected {
        bail!("check returned {errors:?}, expected {expected:?}");
    }
    Ok(())
}

fn read_messages<R: Read>(stream: R, tx: &mpsc::Sender<Result<Value, String>>) {
    let mut reader = BufReader::new(stream);
    loop {
        match Framing::ContentLength.read(&mut reader) {
            Ok(Some(value)) => {
                if tx.send(Ok(value)).is_err() {
                    return;
                }
            }
            Ok(None) => {
                let _ = tx.send(Err("server closed stdout".to_owned()));
                return;
            }
            Err(error) => {
                let _ = tx.send(Err(error.to_string()));
                return;
            }
        }
    }
}

struct LspConnection {
    stdin: ChildStdin,
    messages: Receiver<Result<Value, String>>,
}

impl LspConnection {
    fn new(child: &mut Child) -> Result<Self> {
        let stdin = child.stdin.take().context("missing LSP stdin pipe")?;
        let stdout = child.stdout.take().context("missing LSP stdout pipe")?;
        let (tx, rx) = mpsc::channel();
        // A descendant can inherit stdout and keep the pipe open after the
        // server has stopped. Every receive is bounded by the probe deadline.
        thread::spawn(move || read_messages(stdout, &tx));
        Ok(Self {
            stdin,
            messages: rx,
        })
    }
}

impl Transport for LspConnection {
    fn send(&mut self, message: Map<String, Value>) -> Result<()> {
        Framing::ContentLength.write(&mut self.stdin, &Value::Object(message))
    }

    fn receive(&mut self, context: &str, deadline: Instant) -> Result<Map<String, Value>> {
        let message = match receive_until(&self.messages, deadline) {
            Ok(Ok(message)) => message,
            Ok(Err(error)) => bail!("{context}: {error}"),
            Err(RecvTimeoutError::Timeout) => bail!("{context}: timed out waiting for the server"),
            Err(RecvTimeoutError::Disconnected) => bail!("{context}: server closed stdout"),
        };
        match message {
            Value::Object(object) => Ok(object),
            message => bail!("{context}: invalid JSON-RPC message {message}"),
        }
    }
}

struct LspProbe<'a, T> {
    transport: &'a mut T,
    deadline: Instant,
    request_id: i64,
}

impl<T: Transport> LspProbe<'_, T> {
    fn remaining(&self) -> Option<Duration> {
        self.deadline.checked_duration_since(Instant::now())
    }

    fn send(&mut self, method: &str, params: Option<Value>, request_id: Option<i64>) -> Result<()> {
        let mut message = serde_json::Map::new();
        message.insert("jsonrpc".to_owned(), json!("2.0"));
        message.insert("method".to_owned(), json!(method));
        if let Some(params) = params {
            message.insert("params".to_owned(), params);
        }
        if let Some(id) = request_id {
            message.insert("id".to_owned(), json!(id));
        }
        self.transport.send(message)
    }

    fn receive(&mut self, context: &str) -> Result<Value> {
        let message = Value::Object(self.transport.receive(context, self.deadline)?);
        if message.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            bail!("{context}: invalid JSON-RPC message {message}");
        }
        Ok(message)
    }

    fn request(&mut self, method: &str, params: Option<&Value>) -> Result<Value> {
        for _ in 0..MAX_DIAGNOSTIC_ATTEMPTS {
            if self.remaining().is_none() {
                bail!("{method}: timed out waiting for the server");
            }
            self.request_id += 1;
            self.send(method, params.cloned(), Some(self.request_id))?;
            let mut reply = self.receive(method)?;
            while reply.get("method").is_some() && reply.get("id").is_none() {
                reply = self.receive(method)?;
            }
            if reply.get("method").is_some()
                || reply.get("id").and_then(Value::as_i64) != Some(self.request_id)
            {
                bail!("{method}: unexpected response {reply}");
            }
            if let Some(result) = reply.get("result")
                && reply.get("error").is_none()
            {
                return Ok(result.clone());
            }
            let cancelled = method == "textDocument/diagnostic"
                && reply.get("result").is_none()
                && reply
                    .get("error")
                    .and_then(Value::as_object)
                    .and_then(|err| err.get("code"))
                    .and_then(Value::as_i64)
                    == Some(SERVER_CANCELLED);
            if !cancelled {
                bail!("{method}: unexpected response {reply}");
            }
        }
        bail!("{method}: server cancelled all {MAX_DIAGNOSTIC_ATTEMPTS} attempts");
    }

    fn wait_for_indexing(&mut self) -> Result<()> {
        loop {
            let notice = self.receive("workspace indexing")?;
            if notice.get("method").is_none() || notice.get("id").is_some() {
                bail!("workspace indexing: unexpected message {notice}");
            }
            let is_indexed = notice.get("method").and_then(Value::as_str) == Some("$/logTrace")
                && notice
                    .get("params")
                    .and_then(|p| p.get("message"))
                    .and_then(Value::as_str)
                    .is_some_and(|m| m.starts_with("indexed"));
            if is_indexed {
                return Ok(());
            }
        }
    }
}

fn check_lsp(binary: &Path, project: &Path, daemon_dir: &Path) -> Result<()> {
    let mut stderr_file = tempfile::tempfile().context("creating temporary stderr file")?;
    let stderr_stdio = Stdio::from(stderr_file.try_clone()?);
    let mut child = daemon_command(binary, project, daemon_dir)
        .arg("lsp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(stderr_stdio)
        .spawn()
        .with_context(|| format!("spawning {} lsp", binary.display()))?;

    let mut connection = LspConnection::new(&mut child)?;
    let deadline = Instant::now() + TIMEOUT;
    let outcome = check_lsp_with(&mut connection, project, deadline, || {
        wait_until(&mut child, deadline)
    });

    if outcome.is_err() {
        let _ = child.kill();
        let _ = child.wait();
        if stderr_file.rewind().is_ok() {
            let mut captured = Vec::new();
            if stderr_file.read_to_end(&mut captured).is_ok() {
                let _ = io::stderr().write_all(&captured);
            }
        }
    }
    outcome
}

/// Checks initialization, indexing, the full Java and Kotlin diagnostic reports,
/// and the shutdown/exit conversation over the supplied transport.
///
/// # Errors
///
/// A request fails, violates the protocol, or returns unexpected diagnostics.
pub fn check_lsp_with(
    transport: &mut impl Transport,
    project: &Path,
    deadline: Instant,
    wait: impl FnOnce() -> Result<std::process::ExitStatus>,
) -> Result<()> {
    let mut probe = LspProbe {
        transport,
        deadline,
        request_id: 0,
    };
    let root = file_uri(project)?;
    let project_name = project
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("project");
    let init_result = probe.request(
        "initialize",
        Some(&json!({
            "processId": Value::Null,
            "trace": "messages",
            "initializationOptions": {"trusted": false},
            "rootUri": root,
            "workspaceFolders": [{"uri": root, "name": project_name}],
            "capabilities": {"textDocument": {"diagnostic": {}}},
        })),
    )?;
    ensure!(
        init_result
            .get("capabilities")
            .and_then(|c| c.get("diagnosticProvider"))
            .is_some_and(Value::is_object),
        "initialize: missing diagnostic provider in {init_result}"
    );

    probe.send("initialized", Some(json!({})), None)?;
    probe.wait_for_indexing()?;

    for &(name, language, code) in DOCUMENTS {
        let source = project.join(name);
        let uri = file_uri(&source)?;
        let text = match name {
            "JavaSmoke.java" => JAVA_FIXTURE,
            _ => KOTLIN_FIXTURE,
        };
        probe.send(
            "textDocument/didOpen",
            Some(json!({
                "textDocument": {
                    "uri": uri,
                    "languageId": language,
                    "version": 1,
                    "text": text,
                }
            })),
            None,
        )?;
        let report = probe.request(
            "textDocument/diagnostic",
            Some(&json!({"textDocument": {"uri": uri}})),
        )?;
        let errors: Vec<Option<&str>> = report
            .get("items")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|item| item.get("severity").and_then(Value::as_i64) == Some(1))
            .map(|item| item.get("code").and_then(Value::as_str))
            .collect();
        if report.get("kind").and_then(Value::as_str) != Some("full") || errors != [Some(code)] {
            bail!("diagnostic pull for {name}: expected {code}, got {report}");
        }
    }

    let shutdown_result = probe.request("shutdown", None)?;
    ensure!(
        shutdown_result.is_null(),
        "shutdown: expected a null result"
    );
    probe.send("exit", None, None)?;
    // Leave stdin open until the child exits, so EOF cannot stand in for exit.
    let status = wait()?;
    if status.code() != Some(0) {
        let code = status
            .code()
            .map_or_else(|| "signal".to_owned(), |c| c.to_string());
        bail!("lsp exited {code}, expected 0");
    }
    Ok(())
}

fn check_daemon(directory: &Path) -> Result<()> {
    let deadline = Instant::now() + TIMEOUT;
    check_daemon_with(
        || daemon_log(&OsFiles, directory),
        || {
            if Instant::now() >= deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(100));
            true
        },
    )
}

/// Reads the daemon's log files in path order, skipping unavailable files.
pub fn daemon_log(files: &impl ReadFileSystem, directory: &Path) -> String {
    let mut paths = files.children(&directory.join("vlie")).unwrap_or_default();
    paths.sort();
    let mut log = String::new();
    for path in paths {
        if path.extension().and_then(|e| e.to_str()) == Some("log")
            && let Ok(text) = files.read_text(&path)
        {
            log.push_str(&text);
        }
    }
    log
}

/// Checks that the daemon logged one CLI and one LSP call, and stopped. The
/// pause returns false when the shared deadline expires.
///
/// # Errors
///
/// Call counts or lifetime messages are wrong, or the daemon does not stop.
pub fn check_daemon_with(
    mut read: impl FnMut() -> String,
    mut pause: impl FnMut() -> bool,
) -> Result<()> {
    loop {
        let log = read();
        let command_calls = log.matches(" runs a command call").count();
        let lsp_calls = log.matches(" runs a lsp call").count();
        if command_calls != 1 || lsp_calls != 1 {
            bail!(
                "the daemon ran {{'command': {command_calls}, 'lsp': {lsp_calls}}}, expected one of each\n{log}"
            );
        }
        let starts = log.matches(" started ").count();
        if starts == 0 {
            bail!("the daemon logged no start\n{log}");
        }
        let stops = log.matches(" stopped, ").count();
        ensure!(
            stops <= starts,
            "the daemon logged more stops than starts\n{log}"
        );
        if starts == stops {
            return Ok(());
        }
        if !pause() {
            bail!("the daemon still runs\n{log}");
        }
    }
}
