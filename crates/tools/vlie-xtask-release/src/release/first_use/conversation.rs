// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! First-use event observation and its transport and project ports.

use std::fs;
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Map, Value, json};

use crate::release::{file_uri, server::JsonRpcServer};

use super::diagnostic_matches;

/// Outside-system operations of one first-use diagnostic conversation.
pub trait SessionIo {
    /// Writes a JSON-RPC frame, adding the protocol version.
    ///
    /// # Errors
    ///
    /// The connection cannot send a frame.
    fn send(&mut self, fields: Map<String, Value>) -> Result<()>;

    /// Reads a frame and its arrival time.
    ///
    /// # Errors
    ///
    /// The connection fails, closes, or reaches the deadline.
    fn receive(&mut self, deadline: Instant) -> Result<(Instant, Value)>;

    /// Reads a project file.
    ///
    /// # Errors
    ///
    /// The file is absent or unreadable.
    fn read(&self, path: &Path) -> io::Result<String>;

    /// Checks the presence of a project file.
    fn is_file(&self, path: &Path) -> bool;

    /// The monotonic clock of the conversation.
    fn now(&self) -> Instant;

    /// The client process ID announced at initialization.
    fn process_id(&self) -> u32;
}

struct LiveSession<'a> {
    server: &'a mut JsonRpcServer,
}

impl SessionIo for LiveSession<'_> {
    fn send(&mut self, fields: Map<String, Value>) -> Result<()> {
        self.server.send(fields)
    }

    fn receive(&mut self, deadline: Instant) -> Result<(Instant, Value)> {
        self.server.receive_until(deadline)
    }

    fn read(&self, path: &Path) -> io::Result<String> {
        fs::read_to_string(path)
    }

    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn now(&self) -> Instant {
        Instant::now()
    }

    fn process_id(&self) -> u32 {
        std::process::id()
    }
}

/// The project and observation mode for one first-use conversation.
pub struct SessionOptions<'a> {
    /// Absolute path of the copied project.
    pub project: &'a Path,
    /// The starting instant in measurement mode, or `None` for event order.
    pub started: Option<Instant>,
    /// The deadline budget for the conversation.
    pub timeout: Duration,
}

fn sync_reason(
    io: &impl SessionIo,
    project: &Path,
    status: Option<&str>,
    report: &Value,
) -> Option<String> {
    let non_empty = |key: &str| {
        report[key]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    if status == Some("failed") {
        return non_empty("server_error");
    }
    let from_model = io
        .read(&project.join(".vlie/project.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|model| {
            let items = model["failed_builds"].as_array()?;
            let lines: Vec<String> = items
                .iter()
                .filter_map(|entry| {
                    let path = entry["path"].as_str()?;
                    let error = entry["error"].as_str()?.trim();
                    (!error.is_empty()).then(|| format!("{path}: {error}"))
                })
                .collect();
            (!lines.is_empty()).then(|| lines.join("\n"))
        });
    from_model.or_else(|| non_empty("sync_warning"))
}

fn drain_failed_reason(io: &mut impl SessionIo, report: &mut Value) {
    if report
        .get("server_error")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.trim().is_empty())
    {
        return;
    }
    let deadline = io.now() + Duration::from_millis(250);
    while let Ok((_, message)) = io.receive(deadline) {
        let method = message["method"].as_str();
        let params = &message["params"];
        match method {
            Some("window/showMessageRequest") => {
                if params["type"] == 1 {
                    report["server_error"] = params["message"].clone();
                }
                if let Some(id) = message.get("id") {
                    let _ = send(io, [("id", id.clone()), ("result", Value::Null)]);
                }
                if params["type"] == 1 {
                    return;
                }
            }
            Some("window/logMessage" | "window/showMessage") if params["type"] == 1 => {
                report["server_error"] = params["message"].clone();
                return;
            }
            _ => {}
        }
    }
}

fn send(
    io: &mut impl SessionIo,
    fields: impl IntoIterator<Item = (&'static str, Value)>,
) -> Result<()> {
    io.send(
        fields
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
    )
}

/// Runs the first-use conversation on a live server. An absent starting
/// instant records event order without measuring wall time.
///
/// # Errors
///
/// Initialization, synchronization, or diagnostic observation fails.
pub fn session(
    server: &mut JsonRpcServer,
    project: &Path,
    started: Option<Instant>,
    report: &mut Value,
    timeout: Duration,
) -> Result<()> {
    observe_session(
        &mut LiveSession { server },
        &SessionOptions {
            project,
            started,
            timeout,
        },
        report,
    )
}

/// The expected documents and observation mode for one conversation.
struct Observation<'a> {
    project: &'a Path,
    root: String,
    app: String,
    probe: String,
    measured: bool,
}

impl Observation<'_> {
    fn phase(&self, name: &str) -> String {
        format!("{name}_{}", if self.measured { "s" } else { "event" })
    }

    fn complete(&self, report: &Value) -> bool {
        [
            "sync_accept",
            "sync_start",
            "sync_end",
            "first_syntax",
            "first_correct_semantic",
        ]
        .iter()
        .all(|&key| report.get(self.phase(key)).is_some())
    }

    fn initialize(&self, io: &mut impl SessionIo, message: &Value) -> Result<()> {
        ensure!(
            message.get("error").is_none(),
            "LSP initialization failed: {}",
            message["error"]
        );
        ensure!(
            message.get("result").is_some(),
            "missing LSP initialize result"
        );
        send(
            io,
            [("method", json!("initialized")), ("params", json!({}))],
        )?;
        for (uri, text) in [
            (
                &self.app,
                io.read(&self.project.join("src/main/java/example/App.java"))?,
            ),
            (
                &self.probe,
                "class Syntax {\n    <T> int foo ;\n}\n".to_owned(),
            ),
        ] {
            send(
                io,
                [
                    ("method", json!("textDocument/didOpen")),
                    (
                        "params",
                        json!({"textDocument": {
                            "uri": uri, "languageId": "java", "version": 1, "text": text
                        }}),
                    ),
                ],
            )?;
        }
        Ok(())
    }

    fn reply(
        &self,
        io: &mut impl SessionIo,
        method: &str,
        message: &Value,
        report: &mut Value,
        observed: Value,
    ) -> Result<()> {
        let params = &message["params"];
        let result = match method {
            "workspace/configuration" => json!(vec![
                json!({"sync":"ask", "captureBuildDiagnostics":false});
                params["items"].as_array().map_or(0, Vec::len)
            ]),
            "window/showMessageRequest" => {
                if params["type"] == 1 {
                    report["server_error"] = params["message"].clone();
                }
                let action = params["actions"]
                    .as_array()
                    .and_then(|actions| actions.iter().find(|action| action["title"] == "Sync"));
                if action.is_some() && report.get(self.phase("sync_accept")).is_none() {
                    report[self.phase("sync_accept")] = observed;
                }
                action.cloned().unwrap_or(Value::Null)
            }
            _ => Value::Null,
        };
        send(io, [("id", message["id"].clone()), ("result", result)])
    }

    fn notification(
        &self,
        io: &mut impl SessionIo,
        method: &str,
        params: &Value,
        report: &mut Value,
        observed: Value,
    ) -> Result<()> {
        match method {
            "window/logMessage" | "window/showMessage" if params["type"] == 1 => {
                report["server_error"] = params["message"].clone();
            }
            "window/logMessage" | "window/showMessage"
                if params["type"] == 2
                    && params["message"]
                        .as_str()
                        .is_some_and(|message| message.contains("incomplete model")) =>
            {
                report["sync_warning"] = params["message"].clone();
            }
            "$/progress"
                if params["value"]["kind"] == "begin"
                    && params["value"]["title"]
                        == format!("Syncing {}", self.project.display()) =>
            {
                if report.get(self.phase("sync_start")).is_none() {
                    report[self.phase("sync_start")] = observed;
                }
            }
            "vlie/syncStatus"
                if params["folderUri"] == self.root
                    && report.get(self.phase("sync_end")).is_none() =>
            {
                report[self.phase("sync_end")] = observed;
                let status = params["status"].as_str();
                if status != Some("succeeded") {
                    if status == Some("failed") {
                        drain_failed_reason(io, report);
                    }
                    if let Some(reason) = sync_reason(io, self.project, status, report) {
                        report["sync_reason"] = json!(reason);
                        bail!("sync failed: {params} ({reason})");
                    }
                    bail!("sync failed: {params}");
                }
                ensure!(
                    io.is_file(&self.project.join(".vlie/project.json")),
                    "sync did not create its project model"
                );
            }
            "textDocument/publishDiagnostics" => self.diagnostics(io, params, report, observed)?,
            _ => {}
        }
        Ok(())
    }

    fn diagnostics(
        &self,
        io: &mut impl SessionIo,
        params: &Value,
        report: &mut Value,
        observed: Value,
    ) -> Result<()> {
        let diagnostics = &params["diagnostics"];
        if params["uri"] == self.probe && report.get(self.phase("first_syntax")).is_none() {
            if diagnostics.as_array().is_some_and(|items| {
                items.iter().any(|d| {
                    d["code"] == "J01022" && d["severity"] == 1 && d["range"]["start"]["line"] == 1
                })
            }) {
                report[self.phase("first_syntax")] = observed.clone();
                report
                    .as_object_mut()
                    .context("report object")?
                    .remove("last_syntax_diagnostics");
                send(
                    io,
                    [
                        ("method", json!("textDocument/didClose")),
                        ("params", json!({"textDocument":{"uri":self.probe}})),
                    ],
                )?;
            } else {
                report["last_syntax_diagnostics"] = diagnostics.clone();
            }
        }
        if params["uri"] == self.app
            && report.get(self.phase("sync_end")).is_some()
            && report.get(self.phase("first_correct_semantic")).is_none()
        {
            if diagnostic_matches(diagnostics, "J08001", 9) {
                report[self.phase("first_correct_semantic")] = observed;
                report
                    .as_object_mut()
                    .context("report object")?
                    .remove("last_semantic_diagnostics");
            } else {
                report["last_semantic_diagnostics"] = diagnostics.clone();
            }
        }
        Ok(())
    }
}

/// Observes the initialization, synchronization, and diagnostic events of a
/// first-use conversation through explicit project and transport operations.
/// The result preserves elapsed times in measurement mode, and arrival order
/// in functional mode.
/// # Errors
/// Initialization, synchronization, or required transport and project
/// operations fail before every expected event arrives.
pub fn observe_session(
    io: &mut impl SessionIo,
    options: &SessionOptions<'_>,
    report: &mut Value,
) -> Result<()> {
    ensure!(report.is_object(), "report object");
    let SessionOptions {
        project,
        started,
        timeout,
    } = *options;
    let observation = Observation {
        project,
        root: file_uri(project)?,
        app: file_uri(&project.join("src/main/java/example/App.java"))?,
        probe: file_uri(&project.join("src/main/java/example/Syntax.java"))?,
        measured: started.is_some(),
    };
    let process_id = io.process_id();
    let deadline = io
        .now()
        .checked_add(timeout)
        .context("first-use timeout is out of range")?;
    send(
        io,
        [
            ("id", json!(1)),
            ("method", json!("initialize")),
            (
                "params",
                json!({
                    "processId": process_id, "rootUri": observation.root,
                    "workspaceFolders": [{
                        "uri": observation.root, "name": project.file_name().unwrap_or_default().to_string_lossy()
                    }],
                    "capabilities": {
                        "workspace": {"configuration": true}, "window": {"workDoneProgress": true}
                    }
                }),
            ),
        ],
    )?;
    let mut event = 0u64;
    loop {
        let (stamp, message) = io.receive(deadline)?;
        event += 1;
        let observed = match started {
            Some(started) => json!(
                stamp
                    .checked_duration_since(started)
                    .context("LSP observation predates first-use start")?
                    .as_secs_f64()
            ),
            None => json!(event),
        };
        match message["method"].as_str() {
            None if message["id"] == 1 => observation.initialize(io, &message)?,
            Some(method) if message.get("id").is_some() => {
                observation.reply(io, method, &message, report, observed)?;
            }
            Some(method) => {
                observation.notification(io, method, &message["params"], report, observed)?;
            }
            _ => {}
        }
        if observation.complete(report) {
            return Ok(());
        }
    }
}
