// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Measure first-use diagnostics through the installed Linux candidate.

use std::collections::BTreeMap;
use std::env;
use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::fs;
use std::io::{self, Read, Seek, Write};
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::process::{Pid, PidfdFlags, Signal, pidfd_open};
use serde_json::{Value, json};

use super::server::{Framing, JsonRpcServer};
use super::{canonical_path, file_uri, private_directory, signal_group};
use vlie_xtask_core::actions;
use vlie_xtask_core::filesystem::copy_tree;
use vlie_xtask_core::workspace::workspace_root;

const PROJECTS: [&str; 3] = ["maven", "gradle", "android"];
const LIMIT: f64 = 60.0;
pub const TIMEOUT: Duration = Duration::from_secs(300);
pub type Environment = BTreeMap<OsString, OsString>;

/// Arguments for `cargo xtask release-first-use`.
#[derive(Args)]
pub struct FirstUseArgs {
    /// Directory holding the assembled release assets.
    pub assets: PathBuf,
    /// Release version without leading `v`.
    pub version: String,
    /// JSON report of phase timings or event order.
    pub report: PathBuf,
    /// Check installation and diagnostic event order without measuring time.
    #[arg(long)]
    pub checks_only: bool,
}

fn command(binary: &Path, environment: &Environment, cwd: &Path) -> Command {
    let mut command = Command::new(binary);
    command
        .env_clear()
        .envs(environment)
        .current_dir(cwd)
        .process_group(0);
    command
}

fn wait(command: &mut Command, capture: bool) -> Result<String> {
    wait_for(command, capture, TIMEOUT)
}

pub fn wait_for(command: &mut Command, capture: bool, timeout: Duration) -> Result<String> {
    let mut output = if capture {
        let file = tempfile::tempfile()?;
        command.stdout(Stdio::from(file.try_clone()?));
        Some(file)
    } else {
        None
    };
    let program = command.get_program().to_string_lossy().into_owned();
    let mut child = command
        .spawn()
        .with_context(|| format!("spawning {program}"))?;
    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            signal_group(&child, Signal::KILL);
            let _ = child.wait();
            bail!("{program} timed out");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    ensure!(status.success(), "{program} failed with {status}");
    let mut text = String::new();
    if let Some(file) = &mut output {
        file.rewind()?;
        file.read_to_string(&mut text)?;
    }
    Ok(text)
}

pub fn stop_daemon(binary: &Path, project: &Path, environment: &Environment) -> Result<()> {
    let status = wait(
        command(binary, environment, project).args(["daemon", "status", "--format", "json"]),
        true,
    );
    let descriptor = status.and_then(|status| {
        let value: Value = serde_json::from_str(&status)?;
        let Some(pid) = value["pid"]
            .as_i64()
            .and_then(|pid| i32::try_from(pid).ok())
            .and_then(Pid::from_raw)
        else {
            return Ok(None);
        };
        match pidfd_open(pid, PidfdFlags::empty()) {
            Ok(fd) => Ok(Some(fd)),
            Err(rustix::io::Errno::SRCH) => Ok(None),
            Err(error) => Err(error.into()),
        }
    });
    wait(
        command(binary, environment, project).args(["daemon", "stop"]),
        false,
    )?;
    if let Some(fd) = descriptor? {
        let mut fds = [PollFd::new(&fd, PollFlags::IN)];
        let timeout = Timespec {
            tv_sec: 300,
            tv_nsec: 0,
        };
        ensure!(
            poll(&mut fds, Some(&timeout))? > 0,
            "daemon did not stop before cleanup"
        );
    }
    Ok(())
}

pub fn diagnostic_matches(diagnostics: &Value, code: &str, line: u64) -> bool {
    diagnostics.as_array().is_some_and(|items| {
        items.len() == 1
            && items.iter().all(|d| {
                d["code"] == code
                    && d["severity"] == 1
                    && d["range"]["start"]["line"] == line
                    && !d["message"]
                        .as_str()
                        .unwrap_or_default()
                        .ends_with("[partial analysis]")
            })
    })
}

pub fn validate(report: &Value) -> Result<()> {
    let time = |key: &str| {
        report[key]
            .as_f64()
            .with_context(|| format!("missing {key}"))
    };
    ensure!(
        time("first_syntax_s")? < time("sync_end_s")?,
        "syntax diagnostic arrived after sync ended"
    );
    ensure!(
        report["cache"] != "cached" || time("first_correct_semantic_s")? <= LIMIT,
        "cached first correct diagnostic exceeded 60 seconds"
    );
    Ok(())
}

/// Validate functional first-use results using message arrival order, rather
/// than elapsed seconds. The session returns only when every required event
/// and the exact expected semantic diagnostic arrived.
pub fn validate_checks(report: &Value) -> Result<()> {
    let event = |name: &str| {
        report[name]
            .as_u64()
            .with_context(|| format!("missing {name}"))
    };
    ensure!(
        report["installed"] == true,
        "the installed binary wasn't verified"
    );
    ensure!(report["trusted"] == true, "the project wasn't trusted");
    for name in [
        "sync_accept_event",
        "sync_start_event",
        "sync_end_event",
        "first_syntax_event",
        "first_correct_semantic_event",
    ] {
        event(name)?;
    }
    ensure!(
        event("first_syntax_event")? < event("sync_end_event")?,
        "syntax diagnostic arrived after sync ended"
    );
    ensure!(
        event("sync_end_event")? < event("first_correct_semantic_event")?,
        "semantic diagnostic arrived before sync ended"
    );
    Ok(())
}

fn sync_reason(project: &Path, status: Option<&str>, report: &Value) -> Option<String> {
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
    let from_model = fs::read_to_string(project.join(".vlie/project.json"))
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

fn drain_failed_reason(server: &mut JsonRpcServer, report: &mut Value) {
    if report
        .get("server_error")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.trim().is_empty())
    {
        return;
    }
    let deadline = Instant::now() + Duration::from_millis(250);
    while let Ok((_, message)) = server.receive_until(deadline) {
        let method = message["method"].as_str();
        let params = &message["params"];
        match method {
            Some("window/showMessageRequest") => {
                if params["type"] == 1 {
                    report["server_error"] = params["message"].clone();
                }
                if let Some(id) = message.get("id") {
                    let _ = send(server, json!({"id": id, "result": Value::Null}));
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

fn send(server: &mut JsonRpcServer, message: Value) -> Result<()> {
    let Value::Object(fields) = message else {
        bail!("expected a JSON-RPC object");
    };
    server.send(fields)
}

pub fn session(
    server: &mut JsonRpcServer,
    project: &Path,
    started: Instant,
    report: &mut Value,
    timeout: Duration,
) -> Result<()> {
    session_mode(server, project, Some(started), report, timeout)
}

/// The same first-use session without reading elapsed time for measurements.
pub fn session_checks(
    server: &mut JsonRpcServer,
    project: &Path,
    report: &mut Value,
    timeout: Duration,
) -> Result<()> {
    session_mode(server, project, None, report, timeout)
}

fn session_mode(
    server: &mut JsonRpcServer,
    project: &Path,
    started: Option<Instant>,
    report: &mut Value,
    timeout: Duration,
) -> Result<()> {
    let app = project.join("src/main/java/example/App.java");
    let probe = project.join("src/main/java/example/Syntax.java");
    let app_uri = file_uri(&app)?;
    let probe_uri = file_uri(&probe)?;
    let root = file_uri(project)?;
    send(
        server,
        json!({"id": 1, "method": "initialize", "params": {
            "processId": std::process::id(), "rootUri": root,
            "workspaceFolders": [{
                "uri": root, "name": project.file_name().unwrap_or_default().to_string_lossy()
            }],
            "capabilities": {
                "workspace": {"configuration": true}, "window": {"workDoneProgress": true}
            }
        }}),
    )?;
    let deadline = Instant::now() + timeout;
    let phase = |name: &str| format!("{name}_{}", if started.is_some() { "s" } else { "event" });
    let mut event = 0u64;
    loop {
        let (stamp, message) = server.receive_until(deadline)?;
        event += 1;
        let observed = started.map_or_else(
            || json!(event),
            |started| json!(stamp.duration_since(started).as_secs_f64()),
        );
        let method = message["method"].as_str();
        let params = &message["params"];
        match method {
            None if message["id"] == 1 => {
                ensure!(
                    message.get("error").is_none(),
                    "LSP initialization failed: {}",
                    message["error"]
                );
                ensure!(
                    message.get("result").is_some(),
                    "missing LSP initialize result"
                );
                server.notify("initialized", json!({}))?;
                for (uri, text) in [
                    (&app_uri, fs::read_to_string(&app)?),
                    (
                        &probe_uri,
                        "class Syntax {\n    <T> int foo ;\n}\n".to_owned(),
                    ),
                ] {
                    server.notify(
                        "textDocument/didOpen",
                        json!({"textDocument": {
                            "uri": uri, "languageId": "java", "version": 1, "text": text
                        }}),
                    )?;
                }
            }
            Some(method) if message.get("id").is_some() => {
                let result = match method {
                    "workspace/configuration" => {
                        json!(vec![
                            json!({"sync":"ask", "captureBuildDiagnostics":false});
                            params["items"].as_array().map_or(0, Vec::len)
                        ])
                    }
                    "window/showMessageRequest" => {
                        if params["type"] == 1 {
                            report["server_error"] = params["message"].clone();
                        }
                        let action = params["actions"].as_array().and_then(|actions| {
                            actions.iter().find(|action| action["title"] == "Sync")
                        });
                        if action.is_some() && report.get(phase("sync_accept")).is_none() {
                            report[phase("sync_accept")] = observed.clone();
                        }
                        action.cloned().unwrap_or(Value::Null)
                    }
                    _ => Value::Null,
                };
                send(server, json!({"id": message["id"], "result": result}))?;
            }
            Some("window/logMessage" | "window/showMessage") if params["type"] == 1 => {
                report["server_error"] = params["message"].clone();
            }
            Some("window/logMessage" | "window/showMessage")
                if params["type"] == 2
                    && params["message"]
                        .as_str()
                        .is_some_and(|message| message.contains("incomplete model")) =>
            {
                report["sync_warning"] = params["message"].clone();
            }
            Some("$/progress")
                if params["value"]["kind"] == "begin"
                    && params["value"]["title"] == format!("Syncing {}", project.display()) =>
            {
                if report.get(phase("sync_start")).is_none() {
                    report[phase("sync_start")] = observed.clone();
                }
            }
            Some("vlie/syncStatus") if params["folderUri"] == root => {
                report[phase("sync_end")] = observed.clone();
                let status = params["status"].as_str();
                if status != Some("succeeded") {
                    if status == Some("failed") {
                        drain_failed_reason(server, report);
                    }
                    if let Some(reason) = sync_reason(project, status, report) {
                        report["sync_reason"] = json!(reason);
                        bail!("sync failed: {params} ({reason})");
                    }
                    bail!("sync failed: {params}");
                }
                ensure!(
                    project.join(".vlie/project.json").is_file(),
                    "sync did not create its project model"
                );
            }
            Some("textDocument/publishDiagnostics") => {
                let diagnostics = &params["diagnostics"];
                if params["uri"] == probe_uri && report.get(phase("first_syntax")).is_none() {
                    if diagnostics.as_array().is_some_and(|items| {
                        items.iter().any(|d| {
                            d["code"] == "J01022"
                                && d["severity"] == 1
                                && d["range"]["start"]["line"] == 1
                        })
                    }) {
                        report[phase("first_syntax")] = observed.clone();
                        report
                            .as_object_mut()
                            .context("report object")?
                            .remove("last_syntax_diagnostics");
                        server.notify(
                            "textDocument/didClose",
                            json!({"textDocument": {"uri": probe_uri}}),
                        )?;
                    } else {
                        report["last_syntax_diagnostics"] = diagnostics.clone();
                    }
                }
                if params["uri"] == app_uri
                    && report.get(phase("sync_end")).is_some()
                    && report.get(phase("first_correct_semantic")).is_none()
                {
                    if diagnostic_matches(diagnostics, "J08001", 9) {
                        report[phase("first_correct_semantic")] = observed.clone();
                        report
                            .as_object_mut()
                            .context("report object")?
                            .remove("last_semantic_diagnostics");
                    } else {
                        report["last_semantic_diagnostics"] = diagnostics.clone();
                    }
                }
            }
            _ => {}
        }
        if [
            "sync_accept",
            "sync_start",
            "sync_end",
            "first_syntax",
            "first_correct_semantic",
        ]
        .iter()
        .all(|&key| report.get(phase(key)).is_some())
        {
            return Ok(());
        }
    }
}

fn trial_environment(home: &Path, daemon: &Path, caches: &Path) -> Result<Environment> {
    let excluded = [
        "GRADLE_RO_DEP_CACHE",
        "GRADLE_OPTS",
        "MAVEN_OPTS",
        "MAVEN_CONFIG",
        "JDK_JAVA_OPTIONS",
        "_JAVA_OPTIONS",
        "JAVA_OPTS",
    ];
    let mut environment: Environment = env::vars_os()
        .filter(|(key, _)| {
            let key = key.to_string_lossy();
            !key.starts_with("VLIE_")
                && !key.starts_with("XDG_")
                && !excluded.contains(&key.as_ref())
        })
        .collect();
    let path = env::join_paths(
        std::iter::once(home.join(".local/bin"))
            .chain(env::split_paths(&env::var_os("PATH").unwrap_or_default())),
    )?;
    environment.extend(
        [
            ("HOME", home.as_os_str().to_owned()),
            (
                "TMPDIR",
                home.parent()
                    .context("home parent")?
                    .join("tmp")
                    .into_os_string(),
            ),
            ("PATH", path),
            (
                "JAVA_TOOL_OPTIONS",
                format!("-Duser.home={}", home.display()).into(),
            ),
            ("XDG_CONFIG_HOME", home.join(".config").into_os_string()),
            ("XDG_CACHE_HOME", home.join(".cache").into_os_string()),
            ("XDG_DATA_HOME", home.join(".local/share").into_os_string()),
            ("VLIE_DAEMON_DIR", daemon.as_os_str().to_owned()),
            ("GRADLE_USER_HOME", caches.join("gradle").into_os_string()),
            (
                "MAVEN_ARGS",
                format!("-Dmaven.repo.local={}", caches.join("maven").display()).into(),
            ),
        ]
        .into_iter()
        .map(|(key, value)| (key.into(), value)),
    );
    Ok(environment)
}

pub struct Trial<'a> {
    pub name: &'a str,
    pub mode: &'a str,
    pub assets: &'a Path,
    pub version: &'a str,
    pub base: &'a Path,
    pub caches: &'a Path,
    pub fixtures: &'a Path,
}

fn trial(input: &Trial<'_>, report: &mut Value, checks_only: bool) -> Result<()> {
    let home = input.base.join("home");
    fs::create_dir(&home)?;
    fs::create_dir(input.base.join("tmp"))?;
    let daemon = input.base.join("daemon");
    fs::DirBuilder::new().mode(0o700).create(&daemon)?;
    let project = input.base.join(input.name);
    copy_tree(&input.fixtures.join(input.name), &project)?;
    let mut environment = trial_environment(&home, &daemon, input.caches)?;
    if input.mode == "cached" {
        if input.name == "maven" {
            environment
                .get_mut(OsStr::new("MAVEN_ARGS"))
                .context("Maven arguments")?
                .push(" -o");
        } else {
            let offline = input.caches.join("gradle/init.d/first-use-offline.gradle");
            fs::create_dir_all(offline.parent().context("Gradle init directory")?)?;
            fs::write(offline, "gradle.startParameter.offline = true\n")?;
        }
    }
    let binary = home.join(".local/bin/vlie");
    let started = (!checks_only).then(Instant::now);
    wait(
        command(Path::new("sh"), &environment, &project)
            .arg(input.assets.join("install.sh"))
            .arg("--assets")
            .arg(input.assets)
            .args(["--version", input.version]),
        false,
    )?;
    let version = wait_for(
        command(&binary, &environment, &project).arg("version"),
        true,
        Duration::from_secs(30),
    )?;
    ensure!(
        version.trim() == format!("vlie {}", input.version),
        "incorrect installed version: {version}"
    );
    if let Some(started) = started {
        report["install_s"] = json!(started.elapsed().as_secs_f64());
    } else {
        report["installed"] = json!(true);
    }
    let result = (|| {
        wait(
            command(&binary, &environment, &project)
                .args(["trust", "--grant"])
                .arg(&project),
            false,
        )?;
        if let Some(started) = started {
            report["trust_s"] = json!(started.elapsed().as_secs_f64());
        } else {
            report["trusted"] = json!(true);
        }
        let mut cmd = command(&binary, &environment, &project);
        cmd.arg("lsp");
        let mut server = JsonRpcServer::spawn_command(&mut cmd, Framing::ContentLength, TIMEOUT)?;
        let result = session_mode(&mut server, &project, started, report, TIMEOUT);
        server.stop_group();
        result
    })();
    let stopped = stop_daemon(&binary, &project, &environment);
    let gradle_stopped = if input.name == "maven" {
        Ok(String::new())
    } else {
        wait(
            command(Path::new("gradle"), &environment, &project).arg("--stop"),
            false,
        )
    };
    result?;
    stopped?;
    gradle_stopped?;
    if checks_only {
        validate_checks(report)
    } else {
        validate(report)
    }
}

/// Measures every trial, and passes the summary of those that ran to
/// `summarize`, also when one of them failed.
pub fn report_rows(
    args: &FirstUseArgs,
    fixtures: &Path,
    measure: impl FnMut(&Trial<'_>, &mut Value) -> Result<()>,
    summarize: impl FnOnce(&str) -> Result<()>,
) -> Result<()> {
    let mut reports = Vec::new();
    let measured = measure_rows(args, fixtures, measure, &mut reports);
    let summarized = if reports.is_empty() {
        Ok(())
    } else {
        summarize(&if args.checks_only {
            checks_markdown(&reports)
        } else {
            markdown(&reports)
        })
    };
    measured?;
    ensure!(
        reports.iter().all(|report| report.get("error").is_none()),
        "first-use benchmark failed; see report"
    );
    summarized
}

fn measure_rows(
    args: &FirstUseArgs,
    fixtures: &Path,
    mut measure: impl FnMut(&Trial<'_>, &mut Value) -> Result<()>,
    reports: &mut Vec<Value>,
) -> Result<()> {
    let assets = canonical_path(&args.assets)?;
    for name in PROJECTS {
        let temporary = private_directory("vlie-first-use-").tempdir()?;
        let directory = canonical_path(temporary.path())?;
        let caches = directory.join("build-tool-cache");
        fs::create_dir(&caches)?;
        for mode in ["cold", "cached"] {
            let base = directory.join(mode);
            fs::DirBuilder::new().mode(0o700).create(&base)?;
            let load = if args.checks_only {
                String::new()
            } else {
                fs::read_to_string("/proc/loadavg").unwrap_or_default()
            };
            let load: Vec<_> = load
                .split_whitespace()
                .take(3)
                .filter_map(|value| value.parse::<f64>().ok())
                .collect();
            let mut report = json!({
                "project": name, "cache": mode, "version": args.version, "load": load
            });
            if args.checks_only {
                report["checks_only"] = json!(true);
            }
            let input = Trial {
                name,
                mode,
                assets: &assets,
                version: &args.version,
                base: &base,
                caches: &caches,
                fixtures,
            };
            if let Err(error) = measure(&input, &mut report) {
                report["error"] = json!(format!("{error:#}"));
            }
            writeln!(io::stdout(), "{report}")?;
            reports.push(report);
            fs::write(&args.report, serde_json::to_string_pretty(reports)? + "\n")?;
        }
        if let Err(error) = temporary.close() {
            let report = reports.last_mut().context("missing trial report")?;
            report["cleanup_error"] = json!(error.to_string());
            if report.get("error").is_none() {
                report["error"] = json!("trial directory cleanup failed");
            }
            fs::write(&args.report, serde_json::to_string_pretty(reports)? + "\n")?;
        }
    }
    Ok(())
}

/// The trials as a table, and below it the error of each that failed. A phase
/// that a trial didn't reach has a dash.
pub fn markdown(reports: &[Value]) -> String {
    let mut text = "### First use of an installed release\n\n\
        | Project | Caches | Installed | First syntax error | Synced | First correct diagnostic | Result |\n\
        | --- | --- | --- | --- | --- | --- | --- |\n"
        .to_owned();
    let mut errors = String::new();
    for report in reports {
        let name = |key: &str| escape(report[key].as_str().unwrap_or("unknown"));
        let seconds = |key: &str| {
            report[key]
                .as_f64()
                .map_or_else(|| "–".to_owned(), |value| format!("{value:.1} s"))
        };
        let (project, cache) = (name("project"), name("cache"));
        let result = if report.get("error").is_some() {
            "failed"
        } else {
            "passed"
        };
        let _ = writeln!(
            text,
            "| {project} | {cache} | {} | {} | {} | {} | {result} |",
            seconds("install_s"),
            seconds("first_syntax_s"),
            seconds("sync_end_s"),
            seconds("first_correct_semantic_s"),
        );
        for key in ["error", "cleanup_error"] {
            if let Some(error) = report[key].as_str() {
                let _ = writeln!(errors, "- {project}, {cache}: {}", escape(error));
            }
        }
    }
    if !errors.is_empty() {
        let _ = write!(text, "\nErrors:\n\n{errors}");
    }
    text
}

/// The event-order check results, with no timing columns.
pub fn checks_markdown(reports: &[Value]) -> String {
    let mut text = "### First use of an installed release\n\n| Project | Caches | Result |\n| --- | --- | --- |\n".to_owned();
    for report in reports {
        let field = |key: &str| escape(report[key].as_str().unwrap_or("unknown"));
        let result = report["error"]
            .as_str()
            .map_or_else(|| "passed".to_owned(), escape);
        let _ = writeln!(
            text,
            "| {} | {} | {result} |",
            field("project"),
            field("cache")
        );
    }
    text
}

/// `text` on one line, which can't end a cell or open an HTML element.
fn escape(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace('\\', r"\\")
        .replace('|', r"\|")
        .replace('&', "&amp;")
        .replace('<', "&lt;")
}

/// Measures first-use diagnostics on installed Linux release assets.
pub fn run(args: &FirstUseArgs) -> Result<()> {
    let fixtures = workspace_root()?.join("tools/acceptance");
    report_rows(
        args,
        &fixtures,
        |input, report| trial(input, report, args.checks_only),
        actions::summary,
    )
}
