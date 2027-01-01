// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The engine's process-wide subscriber and command output routing.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::Mutex;
use tracing::Metadata;
use tracing::level_filters::LevelFilter;
use tracing_subscriber::Layer as _;
use tracing_subscriber::filter::{FilterExt as _, dynamic_filter_fn, filter_fn};
use tracing_subscriber::fmt::format::FmtSpan;
use tracing_subscriber::fmt::writer::BoxMakeWriter;
use tracing_subscriber::layer::SubscriberExt;
use vlie::cli::{BenchScenario, Cli, Commands, LogFormat};
use vlie_lsp_protocol::logging::RECORD_TARGET;

use crate::log::RotatingLog;
use vlied_output::streams::report;

/// Which streams the engine serves.
#[derive(Copy, Clone, PartialEq, Eq)]
pub enum LogMode {
    /// An ordinary CLI invocation.
    Cli,
    /// A language server invocation.
    Lsp,
    /// The daemon hosting calls.
    Daemon,
}

const STACK_TARGET: &str = "vlied::logging::stack";

/// Reports the recorded stack configuration warning to this command or session.
pub fn stack_warning() {
    if let Some(warning) = vlie_runtime::depth::stack_size_warning() {
        tracing::warn!(target: STACK_TARGET, "{warning}");
    }
}

/// Installs the daemon's subscriber and the hook that records its panics.
pub fn init_daemon(
    verbose: bool,
    format: LogFormat,
    level: Option<vlie_sync_dispatch::config::LogLevel>,
) -> Option<String> {
    let records = BoxMakeWriter::new(|| vlie_lsp_protocol::logging::ProcessLog);
    let notice = init(
        LogSettings {
            mode: LogMode::Daemon,
            verbose,
            format,
            level,
        },
        Some(records),
    );
    vlie_lsp_protocol::logging::log_panics();
    vlie_lsp_protocol::logging::record_panics();
    notice
}

/// Installs the subscriber of one command. A daemon's worker is given the
/// daemon's log, and adds its panics to it.
pub fn init_command(mode: LogMode, cli: &vlie::cli::Cli, daemon_log: Option<&Path>) {
    let records = daemon_log.map(|path| {
        let records = Records::open(path);
        BoxMakeWriter::new(move || records.clone())
    });
    init(
        LogSettings {
            mode,
            verbose: cli.verbose,
            format: cli.log_format,
            level: None,
        },
        records,
    );
    if daemon_log.is_none() {
        return;
    }
    let (request, named) = request_of(cli);
    let workspace = named
        .canonicalize()
        .or_else(|_| std::path::absolute(&named))
        .unwrap_or(named);
    if mode == LogMode::Lsp {
        vlie_lsp_protocol::logging::log_panics();
    }
    vlie_lsp_protocol::logging::record_panics();
    vlie_lsp_protocol::logging::set_process_origin(request, workspace);
}

/// A worker's records: the daemon's log, or standard error when that can't be
/// written, so none is lost unseen.
#[derive(Clone)]
struct Records(Option<Arc<Mutex<RotatingLog>>>);

impl Records {
    fn open(path: &Path) -> Self {
        match RotatingLog::open(path) {
            Ok(log) => Self(Some(Arc::new(Mutex::new(log)))),
            Err(e) => {
                report(format_args!(
                    "warning: the daemon log {} can't be opened, so records go here: {e}",
                    path.display()
                ));
                Self(None)
            }
        }
    }
}

impl std::io::Write for Records {
    fn write(&mut self, record: &[u8]) -> std::io::Result<usize> {
        let written = self.0.as_ref().map(|log| log.lock().write_all(record));
        if !matches!(written, Some(Ok(()))) {
            vlie_lsp_protocol::logging::Stderr.write_all(record)?;
        }
        Ok(record.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn required(metadata: &Metadata<'_>, phases: bool) -> bool {
    (metadata.target().starts_with("vlie_analysis::driver")
        && *metadata.level() == tracing::Level::ERROR)
        || (phases
            && metadata.target() == vlie_analysis::PHASE_TARGET
            && *metadata.level() <= tracing::Level::INFO)
}

/// Whether an event of no session carries a panic's message, which may quote
/// source text, so a daemon's log leaves it out.
fn may_quote_source(metadata: &Metadata<'_>, phases: bool) -> bool {
    vlie_lsp_protocol::logging::is_unscoped_panic(metadata)
        || (required(metadata, phases) && vlie_lsp_protocol::logging::is_unscoped())
}

fn stage_span(metadata: &Metadata<'_>) -> bool {
    metadata.is_span()
        && metadata.target() != RECORD_TARGET
        && metadata.fields().field("stage").is_some()
}

/// Configuration shared by the process's stderr log layers.
#[derive(Copy, Clone)]
struct LogSettings {
    mode: LogMode,
    verbose: bool,
    format: LogFormat,
    level: Option<vlie_sync_dispatch::config::LogLevel>,
}

/// Installs one subscriber before any engine work. Returns a filter notice
/// for the daemon to repeat to clients sharing its environment.
///
/// `records` is the daemon's log, for a daemon and its workers. It takes the
/// records that no filter drops, such as a session's panic.
fn init(settings: LogSettings, records: Option<BoxMakeWriter>) -> Option<String> {
    let LogSettings {
        mode,
        verbose,
        format,
        level,
    } = settings;
    if format == LogFormat::Json {
        vlie_lsp_protocol::logging::enable_json_fallback();
    }
    let (filter, notice) = if mode == LogMode::Daemon {
        vlie::logging::daemon_filter(level, verbose)
    } else {
        vlie::logging::filter("warn", verbose)
    };
    let phases = std::env::var_os("VLIE_PHASES").is_some();
    let finite = move || match mode {
        LogMode::Cli => true,
        LogMode::Lsp => false,
        LogMode::Daemon => vlie_lsp_protocol::logging::Scope::is_command(),
    };
    let human = format == LogFormat::Human || mode == LogMode::Daemon;
    let human_scope =
        move || format == LogFormat::Human || !vlie_lsp_protocol::logging::is_unscoped();
    let json_scope = move || mode != LogMode::Daemon || vlie_lsp_protocol::logging::is_unscoped();
    let protects_source = move |metadata: &Metadata<'_>| {
        mode == LogMode::Daemon && may_quote_source(metadata, phases)
    };
    // Keep the environment filter outermost so its level hint lets tracing
    // skip disabled call sites without consulting the session scope.
    let stderr = human.then(|| {
        tracing_subscriber::fmt::layer()
            .with_writer(|| vlie_lsp_protocol::logging::Stderr)
            .with_ansi(false)
            .with_target(false)
            .without_time()
            .with_filter(dynamic_filter_fn(move |metadata, _| {
                finite()
                    && !stage_span(metadata)
                    && metadata.target() != RECORD_TARGET
                    && metadata.target() != vlie_analysis::PHASE_TARGET
                    && metadata.target() != vlie_lsp_protocol::logging::DAEMON_TARGET
                    && !required(metadata, phases)
            }))
            .with_filter(
                filter
                    .clone()
                    .or(filter_fn(|metadata| metadata.target() == STACK_TARGET)
                        .with_max_level_hint(LevelFilter::WARN)),
            )
    });
    // LSP and daemon records retain their timestamp and target. Shared
    // client sessions retain their human format in a JSON foreground daemon.
    let server = (mode != LogMode::Cli && human).then(|| {
        tracing_subscriber::fmt::layer()
            .with_writer(|| vlie_lsp_protocol::logging::Stderr)
            .with_ansi(false)
            .with_filter(dynamic_filter_fn(move |metadata, _| {
                !finite()
                    && human_scope()
                    && !stage_span(metadata)
                    && metadata.target() != RECORD_TARGET
                    && !protects_source(metadata)
                    && (metadata.target() == STACK_TARGET
                        || !vlie_lsp_protocol::logging::sent_typed(metadata))
            }))
            .with_filter(
                filter
                    .clone()
                    .or(filter_fn(|metadata| metadata.target() == STACK_TARGET)
                        .with_max_level_hint(LevelFilter::WARN)),
            )
    });
    // Stage spans have their own close formatters, so ordinary spans (such
    // as LSP requests) keep their existing event-only logging. Disable
    // timestamps on the finite event formatter alone to retain span timings.
    let command_stages = human.then(|| {
        tracing_subscriber::fmt::layer()
            .event_format(
                tracing_subscriber::fmt::format()
                    .without_time()
                    .with_target(false),
            )
            .with_writer(|| vlie_lsp_protocol::logging::Stderr)
            .with_ansi(false)
            .with_span_events(FmtSpan::CLOSE)
            .with_filter(dynamic_filter_fn(move |metadata, _| {
                finite() && stage_span(metadata)
            }))
            .with_filter(filter.clone())
    });
    let server_stages = (mode != LogMode::Cli && human).then(|| {
        tracing_subscriber::fmt::layer()
            .with_writer(|| vlie_lsp_protocol::logging::Stderr)
            .with_ansi(false)
            .with_span_events(FmtSpan::CLOSE)
            .with_filter(dynamic_filter_fn(move |metadata, _| {
                !finite() && human_scope() && stage_span(metadata) && !protects_source(metadata)
            }))
            .with_filter(filter.clone())
    });
    let json = (format == LogFormat::Json).then(|| {
        tracing_subscriber::fmt::layer()
            .json()
            .with_current_span(true)
            .with_span_list(true)
            .with_writer(|| vlie_lsp_protocol::logging::Stderr)
            .with_ansi(false)
            .with_filter(dynamic_filter_fn(move |metadata, _| {
                json_scope()
                    && metadata.target() != RECORD_TARGET
                    && if finite() {
                        metadata.target() != vlie_analysis::PHASE_TARGET
                    } else {
                        !protects_source(metadata)
                            && (metadata.target() == STACK_TARGET
                                || !vlie_lsp_protocol::logging::sent_typed(metadata))
                    }
            }))
            .with_filter(
                filter.clone().or(filter_fn(move |metadata| {
                    metadata.target() == STACK_TARGET
                        || (mode == LogMode::Cli && required(metadata, false))
                })
                .with_max_level_hint(LevelFilter::WARN)),
            )
    });
    // The ordinary JSON layer also admits stage spans for event context.
    // Only the stage formatter emits their close records.
    let json_stages = (format == LogFormat::Json).then(|| {
        tracing_subscriber::fmt::layer()
            .json()
            .with_current_span(true)
            .with_span_list(true)
            .with_writer(|| vlie_lsp_protocol::logging::Stderr)
            .with_ansi(false)
            .with_span_events(FmtSpan::CLOSE)
            .with_filter(dynamic_filter_fn(move |metadata, _| {
                json_scope() && stage_span(metadata) && !protects_source(metadata)
            }))
            .with_filter(filter.clone())
    });
    // Phase reports are always plain, as are mandatory driver records in
    // human mode. Each is emitted once, independently of the filter.
    let command = tracing_subscriber::fmt::layer()
        .with_writer(|| vlie_lsp_protocol::logging::Stderr)
        .with_ansi(false)
        .with_target(false)
        .without_time()
        .with_level(false)
        .with_filter(
            dynamic_filter_fn(move |metadata, _| {
                finite()
                    && required(metadata, phases)
                    && (format == LogFormat::Human
                        || mode == LogMode::Daemon
                        || metadata.target() == vlie_analysis::PHASE_TARGET)
            })
            .with_max_level_hint(if phases {
                LevelFilter::INFO
            } else {
                LevelFilter::ERROR
            }),
        );
    let client = (mode != LogMode::Cli).then(|| {
        vlie_lsp_protocol::logging::ClientLog
            .with_filter(dynamic_filter_fn(move |metadata, _| {
                metadata.target() != STACK_TARGET && !finite()
            }))
            .with_filter(filter)
    });
    let records = records.map(|writer| {
        let layer = tracing_subscriber::fmt::layer()
            .with_writer(writer)
            .with_ansi(false);
        // A foreground daemon writes its own records to stderr. A worker
        // still writes records to the background daemon's human log.
        let layer = if mode == LogMode::Daemon && format == LogFormat::Json {
            layer
                .json()
                .with_current_span(false)
                .with_span_list(false)
                .boxed()
        } else {
            layer.boxed()
        };
        layer.with_filter(
            filter_fn(|metadata| metadata.target() == RECORD_TARGET)
                .with_max_level_hint(LevelFilter::INFO),
        )
    });
    let trace = (mode == LogMode::Daemon).then(crate::trace::layer);
    // Build the selected filtered layers on the same registry. This keeps
    // the subscriber's type independent of the number of formatters.
    let layers = [
        stderr.map(|layer| layer.boxed()),
        server.map(|layer| layer.boxed()),
        command_stages.map(|layer| layer.boxed()),
        server_stages.map(|layer| layer.boxed()),
        json.map(|layer| layer.boxed()),
        json_stages.map(|layer| layer.boxed()),
        Some(command.boxed()),
        client.map(|layer| layer.boxed()),
        records.map(|layer| layer.boxed()),
        trace.map(|layer| layer.boxed()),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>();
    let subscriber = tracing_subscriber::registry().with(layers);
    if let Err(e) = tracing::subscriber::set_global_default(subscriber) {
        report(format_args!("The log isn't installed: {e}"));
    }
    if let Some(notice) = &notice {
        report(format_args!("{notice}"));
    }
    notice
}

/// The name a record gives the call that runs `cli`, and the workspace it
/// names, as the caller wrote it.
pub fn request_of(cli: &Cli) -> (&'static str, PathBuf) {
    let here = || PathBuf::from(".");
    match &cli.command {
        Some(Commands::Check(check)) => ("check", check.project.clone()),
        Some(Commands::Bench {
            scenario: BenchScenario::Query { project_dir, .. },
        }) => ("bench query", project_dir.clone()),
        Some(Commands::Sync { project_dir, .. }) => ("sync", project_dir.clone()),
        Some(Commands::Run { workspace, .. }) => ("run", workspace.root.clone()),
        Some(Commands::Eval { workspace, .. }) => ("eval", workspace.root.clone()),
        Some(Commands::Def(query)) => ("def", query.workspace.root.clone()),
        Some(Commands::TypeDef(query)) => ("type-def", query.workspace.root.clone()),
        Some(Commands::Impls(query)) => ("impls", query.workspace.root.clone()),
        Some(Commands::Refs(query)) => ("refs", query.workspace.root.clone()),
        Some(Commands::Hierarchy { query, .. }) => ("hierarchy", query.workspace.root.clone()),
        Some(Commands::Symbols(query)) => ("symbols", query.workspace.root.clone()),
        Some(Commands::Outline(query)) => ("outline", query.workspace.root.clone()),
        Some(Commands::Hover(query)) => ("hover", query.workspace.root.clone()),
        Some(Commands::TypeAt(query)) => ("type-at", query.workspace.root.clone()),
        Some(Commands::Trust { grant, revoke }) => (
            "trust",
            grant.clone().or(revoke.clone()).unwrap_or_else(here),
        ),
        Some(Commands::Fmt { paths, .. }) => ("fmt", paths.first().cloned().unwrap_or_else(here)),
        Some(Commands::Fix { project_dir, .. }) => ("fix", project_dir.clone()),
        Some(Commands::Lsp { .. }) => ("lsp", here()),
        Some(Commands::Mcp { root }) => ("mcp", root.clone()),
        _ => ("command", here()),
    }
}

/// Records the daemon's stop whatever the filter says, with the workspaces it
/// held. A daemon stops only once no request is in flight.
pub fn record_stop(reason: &str, workspaces: &str) {
    tracing::info!(
        target: RECORD_TARGET,
        workspace = %workspaces,
        request = "none",
        "stopped, as {reason}"
    );
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use super::*;

    #[test]
    fn json_records_carry_span_context() {
        const CHILD: &str = "VLIE_TEST_JSON_LOG";
        if std::env::var_os(CHILD).is_some() {
            let _notice = init(
                LogSettings {
                    mode: LogMode::Cli,
                    verbose: false,
                    format: LogFormat::Json,
                    level: None,
                },
                None,
            );
            let file = tracing::info_span!("file", path = "A.java");
            let _file = file.enter();
            let body = tracing::debug_span!("body", function = "method");
            let _body = body.enter();
            tracing::debug!(work = 2, "analyzed");
            return;
        }
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "logging::tests::json_records_carry_span_context",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("VLIE_LOG", "debug")
            .env_remove("VLIE_PHASES")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let record: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(record["level"], "DEBUG");
        assert_eq!(record["fields"]["work"], 2);
        assert_eq!(record["span"]["name"], "body");
        assert_eq!(record["spans"][0]["path"], "A.java");
        assert_eq!(record["spans"][1]["name"], "body");
    }

    #[test]
    fn disabled_events_respect_process_log_level() {
        const CHILD: &str = "VLIE_TEST_LOG_LEVEL";
        if let Ok(mode) = std::env::var(CHILD) {
            let mode = match mode.as_str() {
                "cli" => LogMode::Cli,
                "lsp" => LogMode::Lsp,
                "daemon" => LogMode::Daemon,
                _ => panic!("unknown log mode {mode}"),
            };
            let _notice = init(
                LogSettings {
                    mode,
                    verbose: false,
                    format: LogFormat::Human,
                    level: None,
                },
                None,
            );
            assert_eq!(LevelFilter::current(), LevelFilter::WARN);
            return;
        }
        for mode in ["cli", "lsp", "daemon"] {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "logging::tests::disabled_events_respect_process_log_level",
                    "--nocapture",
                ])
                .env(CHILD, mode)
                .env("VLIE_LOG", "warn")
                .env_remove("VLIE_PHASES")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{mode}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }

    #[test]
    fn check_logs_panics_with_and_without_phases() {
        // A fresh process exercises the global subscriber used by pool workers
        // and lets us assert on stderr without changing other tests' logging.
        const CHILD: &str = "VLIE_TEST_CHECK_LOG";
        if let Ok(format) = std::env::var(CHILD) {
            let format = if format == "json" {
                LogFormat::Json
            } else {
                LogFormat::Human
            };
            let _notice = init(
                LogSettings {
                    mode: LogMode::Cli,
                    verbose: false,
                    format,
                    level: None,
                },
                None,
            );
            let stage = "forcing";
            let message = "body failed";
            tracing::error!(target: "vlie_analysis::driver::unit", file = "C.kt", stage, message, "analysis panicked");
            tracing::info!(target: vlie_analysis::PHASE_TARGET, "[phase] estimate");
            tracing::warn!("ordinary warning");
            tracing::info!("ordinary info");
            drop(tracing::info_span!("ordinary_span"));
            drop(tracing::info_span!("startup_stage", stage = "test"));
            return;
        }
        for (filter, warn, info) in [
            ("off", false, false),
            ("warn", true, false),
            ("[", true, false),
            ("info", true, true),
        ] {
            for phases in [false, true] {
                for format in ["human", "json"] {
                    let mut child = std::process::Command::new(std::env::current_exe().unwrap());
                    child
                        .args([
                            "--exact",
                            "logging::tests::check_logs_panics_with_and_without_phases",
                            "--nocapture",
                        ])
                        .env(CHILD, format)
                        .env_remove("VLIE_PHASES")
                        .env("VLIE_LOG", filter);
                    if phases {
                        child.env("VLIE_PHASES", "1");
                    }
                    let output = child.output().unwrap();
                    let stderr = String::from_utf8(output.stderr).unwrap();
                    assert!(output.status.success(), "{stderr}");
                    for detail in ["analysis panicked", "C.kt", "forcing", "body failed"] {
                        assert_eq!(stderr.matches(detail).count(), 1, "{stderr}");
                    }
                    assert_eq!(
                        stderr.matches("[phase] estimate").count(),
                        usize::from(phases),
                        "{stderr}"
                    );
                    assert_eq!(stderr.contains("ordinary warning"), warn, "{stderr}");
                    assert_eq!(stderr.contains("ordinary info"), info, "{stderr}");
                    assert!(!stderr.contains("ordinary_span"), "{stderr}");
                    if format == "json" {
                        let stage_closed = stderr
                            .lines()
                            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
                            .any(|record| {
                                record["span"]["name"] == "startup_stage"
                                    && record["span"]["stage"] == "test"
                                    && record["fields"]["message"] == "close"
                                    && record["fields"]["time.busy"].is_string()
                                    && record["fields"]["time.idle"].is_string()
                            });
                        assert_eq!(stage_closed, info, "{stderr}");
                        let driver = stderr
                            .lines()
                            .find(|line| line.contains("analysis panicked"))
                            .unwrap();
                        let driver: serde_json::Value = serde_json::from_str(driver).unwrap();
                        assert_eq!(driver["level"], "ERROR");
                        assert_eq!(driver["fields"]["file"], "C.kt");
                        if phases {
                            assert!(stderr.lines().any(|line| line == "[phase] estimate"));
                        }
                    } else {
                        assert_eq!(
                            stderr.contains("startup_stage{stage=\"test\"}: close"),
                            info,
                            "{stderr}"
                        );
                    }
                }
            }
        }
    }

    /// A daemon keeps its records whatever the filter says, and no panic's
    /// message, whether the panic is a session's or nobody's.
    #[test]
    fn records_pass_every_filter_without_a_panic_message() {
        const CHILD: &str = "VLIE_TEST_RECORDS";
        if let Ok(format) = std::env::var(CHILD) {
            let format = if format == "json" {
                LogFormat::Json
            } else {
                LogFormat::Human
            };
            let _notice = init_daemon(false, format, None);
            let panics = || {
                let _ = vlie_runtime::isolation::catch(|| panic!("class SecretSource"));
                tracing::error!(
                    target: "vlie_analysis::driver::unit",
                    message = "SecretSource",
                    "analysis panicked"
                );
            };
            panics();
            {
                let scope = vlie_lsp_protocol::logging::Scope::new(std::io::sink());
                let _entered = scope.context().enter();
                panics();
            }
            vlie_lsp_protocol::logging::set_process_origin("check", "/work/space".into());
            panics();
            record_stop("the system reports memory pressure", "/work/space");
            return;
        }
        for format in ["human", "json"] {
            for filter in ["off", "trace"] {
                let output = std::process::Command::new(std::env::current_exe().unwrap())
                    .args([
                        "--exact",
                        "logging::tests::records_pass_every_filter_without_a_panic_message",
                        "--nocapture",
                    ])
                    .env(CHILD, format)
                    .env("VLIE_LOG", filter)
                    .env_remove("VLIE_PHASES")
                    .output()
                    .unwrap();
                let stderr = String::from_utf8_lossy(&output.stderr);
                assert!(output.status.success(), "{stderr}");
                assert_eq!(stderr.matches("a panic").count(), 3, "{filter}: {stderr}");
                let stop = stderr
                    .lines()
                    .find(|line| line.contains("stopped, as the system reports memory pressure"))
                    .expect("the stop is recorded");
                if format == "json" {
                    let records: Vec<serde_json::Value> = stderr
                        .lines()
                        .map(|line| {
                            serde_json::from_str(line).unwrap_or_else(|e| panic!("{e}: {line}"))
                        })
                        .collect();
                    let stop: serde_json::Value = serde_json::from_str(stop).unwrap();
                    assert_eq!(stop["fields"]["workspace"], "/work/space");
                    assert_eq!(stop["fields"]["request"], "none");
                    assert!(
                        records
                            .iter()
                            .filter(|record| record["target"] == RECORD_TARGET)
                            .all(|record| record.get("span").is_none()
                                && record.get("spans").is_none()),
                        "{stderr}"
                    );
                } else {
                    for part in ["workspace=/work/space", "request=\"none\""] {
                        assert!(stop.contains(part), "{part}: {stop}");
                    }
                }
                for part in ["/work/space", "check", "lsp", "logging.rs:"] {
                    assert!(stderr.contains(part), "{part}: {stderr}");
                }
                assert!(!stderr.contains("SecretSource"), "{filter}: {stderr}");
            }
        }
    }

    #[test]
    fn a_worker_without_the_daemon_log_reports_it() {
        let dir = tempfile::tempdir().unwrap();
        // A directory can't be opened as the log.
        assert!(Records::open(dir.path()).0.is_none());
        let path = dir.path().join("vlied.log");
        Records::open(&path).write_all(b"record\n").unwrap();
        assert_eq!(std::fs::read(path).unwrap(), b"record\n");
    }
}
