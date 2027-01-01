// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Exercise a release binary's CLI analysis and LSP stdio transport.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitCode, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail, ensure};
use clap::Args;
use serde_json::{Value, json};

use super::{canonical_path, file_uri, private_directory, wait_until};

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
    binary: PathBuf,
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
        check_project(&binary, &project, daemon_dir.path())?;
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

fn check_project(binary: &Path, project: &Path, daemon_dir: &Path) -> Result<()> {
    let mut child = daemon_command(binary, project, daemon_dir)
        .args(["check", "--no-sync", "--format", "json", "--limit", "0"])
        .arg(project)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("spawning {}", binary.display()))?;

    let mut stdout = child.stdout.take().context("missing check stdout pipe")?;
    let mut stderr = child.stderr.take().context("missing check stderr pipe")?;
    let out_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        buf
    });
    let err_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stderr.read_to_end(&mut buf);
        buf
    });

    let status = wait_until(&mut child, Instant::now() + TIMEOUT)?;
    let stdout_bytes = out_handle
        .join()
        .map_err(|_| anyhow!("stdout reader panicked"))?;
    let stderr_bytes = err_handle
        .join()
        .map_err(|_| anyhow!("stderr reader panicked"))?;

    if status.code() != Some(1) {
        let code = status
            .code()
            .map_or_else(|| "signal".to_owned(), |c| c.to_string());
        bail!(
            "check exited {code}, expected 1\n{}",
            String::from_utf8_lossy(&stderr_bytes)
        );
    }

    let stdout_text = String::from_utf8(stdout_bytes).context("decoding check stdout as UTF-8")?;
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
        let mut headers = BTreeMap::new();
        loop {
            let mut line = Vec::new();
            match reader.read_until(b'\n', &mut line) {
                Ok(0) => {
                    let _ = tx.send(Err("server closed stdout".to_owned()));
                    return;
                }
                Ok(_) => {}
                Err(error) => {
                    let _ = tx.send(Err(error.to_string()));
                    return;
                }
            }
            if line == b"\r\n" {
                break;
            }
            let text = match String::from_utf8(line) {
                Ok(text) => text,
                Err(error) => {
                    let _ = tx.send(Err(error.to_string()));
                    return;
                }
            };
            let Some((name, value)) = text.split_once(':') else {
                let _ = tx.send(Err(format!("invalid LSP header {text:?}")));
                return;
            };
            headers.insert(name.to_ascii_lowercase(), value.trim().to_owned());
        }

        let length = match headers
            .get("content-length")
            .ok_or_else(|| "missing Content-Length header".to_owned())
            .and_then(|raw| {
                raw.parse::<isize>()
                    .map_err(|error| format!("invalid LSP Content-Length {raw:?}: {error}"))
            }) {
            Ok(len) if len > 0 => len as usize,
            Ok(len) => {
                let _ = tx.send(Err(format!("invalid LSP Content-Length {len}")));
                return;
            }
            Err(error) => {
                let _ = tx.send(Err(error));
                return;
            }
        };

        let mut body = vec![0u8; length];
        if let Err(error) = reader.read_exact(&mut body) {
            let message = if error.kind() == io::ErrorKind::UnexpectedEof {
                "server closed stdout mid-message".to_owned()
            } else {
                error.to_string()
            };
            let _ = tx.send(Err(message));
            return;
        }
        match serde_json::from_slice::<Value>(&body) {
            Ok(value) => {
                if tx.send(Ok(value)).is_err() {
                    return;
                }
            }
            Err(error) => {
                let _ = tx.send(Err(error.to_string()));
                return;
            }
        }
    }
}

struct LspProbe {
    stdin: ChildStdin,
    messages: Receiver<Result<Value, String>>,
    deadline: Instant,
    request_id: i64,
    reader: Option<JoinHandle<()>>,
}

impl LspProbe {
    fn new(child: &mut Child) -> Result<Self> {
        let stdin = child.stdin.take().context("missing LSP stdin pipe")?;
        let stdout = child.stdout.take().context("missing LSP stdout pipe")?;
        let (tx, rx) = mpsc::channel();
        let reader = thread::spawn(move || read_messages(stdout, &tx));
        Ok(Self {
            stdin,
            messages: rx,
            deadline: Instant::now() + TIMEOUT,
            request_id: 0,
            reader: Some(reader),
        })
    }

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
        let body = serde_json::to_vec(&Value::Object(message))?;
        write!(self.stdin, "Content-Length: {}\r\n\r\n", body.len())?;
        self.stdin.write_all(&body)?;
        self.stdin.flush()?;
        Ok(())
    }

    fn receive(&self, context: &str) -> Result<Value> {
        let Some(remaining) = self.remaining() else {
            bail!("{context}: timed out waiting for the server");
        };
        let message = match self.messages.recv_timeout(remaining) {
            Ok(Ok(message)) => message,
            Ok(Err(error)) => bail!("{context}: {error}"),
            Err(RecvTimeoutError::Timeout) => {
                bail!("{context}: timed out waiting for the server")
            }
            Err(RecvTimeoutError::Disconnected) => {
                bail!("{context}: server closed stdout")
            }
        };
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

    fn wait_for_indexing(&self) -> Result<()> {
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

    fn join_reader(&mut self) {
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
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

    let mut probe = LspProbe::new(&mut child)?;
    let outcome = (|| -> Result<()> {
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
            let text = fs::read_to_string(&source)?;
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
            if report.get("kind").and_then(Value::as_str) != Some("full") || errors != [Some(code)]
            {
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
        let status = wait_until(&mut child, probe.deadline)?;
        if status.code() != Some(0) {
            let code = status
                .code()
                .map_or_else(|| "signal".to_owned(), |c| c.to_string());
            bail!("lsp exited {code}, expected 0");
        }
        Ok(())
    })();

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
    probe.join_reader();
    outcome
}

fn check_daemon(directory: &Path) -> Result<()> {
    let deadline = Instant::now() + TIMEOUT;
    let log_dir = directory.join("vlie");
    loop {
        let mut log = String::new();
        if let Ok(entries) = fs::read_dir(&log_dir) {
            let mut paths: Vec<PathBuf> = entries
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| path.extension().and_then(|e| e.to_str()) == Some("log"))
                .collect();
            paths.sort();
            for path in paths {
                if let Ok(text) = fs::read_to_string(&path) {
                    log.push_str(&text);
                }
            }
        }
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
        if starts == log.matches(" stopped, ").count() {
            return Ok(());
        }
        if Instant::now() >= deadline {
            bail!("the daemon still runs\n{log}");
        }
        thread::sleep(Duration::from_millis(100));
    }
}
