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
use super::{canonical_path, private_directory, signal_group};
use vlie_xtask_core::actions;
use vlie_xtask_core::filesystem::effects::FileSystem;
use vlie_xtask_core::filesystem::{OsFiles, copy_tree};
use vlie_xtask_core::workspace::workspace_root;

mod conversation;

pub use conversation::{SessionIo, SessionOptions, observe_session, session};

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

/// Verifies the cumulative phase timings of a measured first-use trial.
///
/// # Errors
///
/// A measurement is absent, invalid, out of order, or above the cached
/// diagnostic budget.
pub fn validate(report: &Value) -> Result<()> {
    let time = |key: &str| {
        report[key]
            .as_f64()
            .filter(|value| value.is_finite() && *value >= 0.0)
            .with_context(|| format!("missing or invalid {key}"))
    };
    let installed = time("install_s")?;
    let trusted = time("trust_s")?;
    let accepted = time("sync_accept_s")?;
    let started = time("sync_start_s")?;
    let ended = time("sync_end_s")?;
    let syntax = time("first_syntax_s")?;
    let semantic = time("first_correct_semantic_s")?;
    ensure!(
        installed <= trusted && trusted <= accepted && accepted <= started && started <= ended,
        "installation, trust, and sync timings are out of order"
    );
    ensure!(syntax < ended, "syntax diagnostic arrived after sync ended");
    ensure!(
        ended < semantic,
        "semantic diagnostic arrived before sync ended"
    );
    let cache = report["cache"]
        .as_str()
        .filter(|name| matches!(*name, "cold" | "cached"))
        .context("missing or invalid cache mode")?;
    ensure!(
        cache != "cached" || semantic <= LIMIT,
        "cached first correct diagnostic exceeded 60 seconds"
    );
    Ok(())
}

/// Validates functional first-use results using message arrival order, rather
/// than elapsed seconds. All events must be distinct and the sync acceptance,
/// start, and completion must be ordered.
///
/// # Errors
///
/// An installation, trust, or observation event is absent or out of order.
pub fn validate_checks(report: &Value) -> Result<()> {
    let event = |name: &str| {
        report[name]
            .as_u64()
            .filter(|ordinal| *ordinal > 0)
            .with_context(|| format!("missing or invalid {name}"))
    };
    ensure!(
        report["installed"] == true,
        "the installed binary wasn't verified"
    );
    ensure!(report["trusted"] == true, "the project wasn't trusted");
    let accepted = event("sync_accept_event")?;
    let started = event("sync_start_event")?;
    let ended = event("sync_end_event")?;
    let syntax = event("first_syntax_event")?;
    let semantic = event("first_correct_semantic_event")?;
    let distinct = std::collections::BTreeSet::from([accepted, started, ended, syntax, semantic]);
    ensure!(distinct.len() == 5, "first-use events are not distinct");
    ensure!(
        accepted < started && started < ended,
        "sync acceptance, start, and completion are out of order"
    );
    ensure!(syntax < ended, "syntax diagnostic arrived after sync ended");
    ensure!(
        ended < semantic,
        "semantic diagnostic arrived before sync ended"
    );
    Ok(())
}

/// Builds the trial's isolated environment from the caller's environment.
///
/// # Errors
///
/// The home has no parent or the executable search path cannot be joined.
pub fn trial_environment(
    home: &Path,
    daemon: &Path,
    caches: &Path,
    inherited: impl IntoIterator<Item = (OsString, OsString)>,
) -> Result<Environment> {
    let excluded = [
        "GRADLE_RO_DEP_CACHE",
        "GRADLE_OPTS",
        "MAVEN_OPTS",
        "MAVEN_CONFIG",
        "JDK_JAVA_OPTIONS",
        "_JAVA_OPTIONS",
        "JAVA_OPTS",
    ];
    let mut environment: Environment = inherited
        .into_iter()
        .filter(|(key, _)| {
            let key = key.to_string_lossy();
            !key.starts_with("VLIE_")
                && !key.starts_with("XDG_")
                && !excluded.contains(&key.as_ref())
        })
        .collect();
    let path = env::join_paths(
        std::iter::once(home.join(".local/bin")).chain(env::split_paths(
            environment
                .get(OsStr::new("PATH"))
                .map(OsString::as_os_str)
                .unwrap_or_default(),
        )),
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

/// Sets cached trials offline using Maven's arguments or Gradle's init file.
/// Cold trials do not change the cache.
///
/// # Errors
///
/// Required Maven arguments or the Gradle init directory cannot be configured.
pub fn configure_cache(
    files: &mut impl FileSystem,
    environment: &mut Environment,
    input: &Trial<'_>,
) -> Result<()> {
    if input.mode == "cached" {
        if input.name == "maven" {
            environment
                .get_mut(OsStr::new("MAVEN_ARGS"))
                .context("Maven arguments")?
                .push(" -o");
        } else {
            let offline = input.caches.join("gradle/init.d/first-use-offline.gradle");
            files.create_dir_all(offline.parent().context("Gradle init directory")?)?;
            files.write(&offline, b"gradle.startParameter.offline = true\n")?;
        }
    }
    Ok(())
}

fn trial(input: &Trial<'_>, report: &mut Value, checks_only: bool) -> Result<()> {
    let home = input.base.join("home");
    fs::create_dir(&home)?;
    fs::create_dir(input.base.join("tmp"))?;
    let daemon = input.base.join("daemon");
    fs::DirBuilder::new().mode(0o700).create(&daemon)?;
    let project = input.base.join(input.name);
    copy_tree(&input.fixtures.join(input.name), &project)?;
    let mut environment = trial_environment(&home, &daemon, input.caches, env::vars_os())?;
    configure_cache(&mut OsFiles, &mut environment, input)?;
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
        let result = session(&mut server, &project, started, report, TIMEOUT);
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
