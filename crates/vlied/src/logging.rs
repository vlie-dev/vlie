// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The engine's process-wide subscriber and command output routing.

use std::path::Path;
use std::sync::Arc;

use parking_lot::Mutex;
use tracing::Metadata;
use tracing::level_filters::LevelFilter;
use tracing_subscriber::Layer as _;
use tracing_subscriber::filter::{FilterExt as _, dynamic_filter_fn, filter_fn};
use tracing_subscriber::fmt::format::FmtSpan;
use tracing_subscriber::fmt::writer::BoxMakeWriter;
use tracing_subscriber::layer::SubscriberExt;
use vlie_lsp::logging::RECORD_TARGET;

use crate::daemon::RotatingLog;
use crate::streams::report;

/// Which streams the engine serves.
#[derive(Copy, Clone, PartialEq, Eq)]
pub(crate) enum LogMode {
    Cli,
    Lsp,
    Daemon,
}

const STACK_TARGET: &str = "vlied::logging::stack";

/// Reports the recorded stack configuration warning to this command or session.
pub(crate) fn stack_warning() {
    if let Some(warning) = vlie_common::depth::stack_size_warning() {
        tracing::warn!(target: STACK_TARGET, "{warning}");
    }
}

/// Installs the daemon's subscriber and the hook that records its panics.
pub(crate) fn init_daemon(
    verbose: bool,
    level: Option<vlie_project::config::LogLevel>,
) -> Option<String> {
    let records = BoxMakeWriter::new(|| vlie_lsp::logging::ProcessLog);
    let notice = init(LogMode::Daemon, verbose, level, Some(records));
    vlie_lsp::logging::log_panics();
    vlie_lsp::logging::record_panics();
    notice
}

/// Installs the subscriber of one command. A daemon's worker is given the
/// daemon's log, and adds its panics to it.
pub(crate) fn init_command(mode: LogMode, cli: &vlie::cli::Cli, daemon_log: Option<&Path>) {
    let records = daemon_log.map(|path| {
        let records = Records::open(path);
        BoxMakeWriter::new(move || records.clone())
    });
    init(mode, cli.verbose, None, records);
    if daemon_log.is_none() {
        return;
    }
    let (request, named) = crate::daemon::request_of(cli);
    let workspace = named
        .canonicalize()
        .or_else(|_| std::path::absolute(&named))
        .unwrap_or(named);
    if mode == LogMode::Lsp {
        vlie_lsp::logging::log_panics();
    }
    vlie_lsp::logging::record_panics();
    vlie_lsp::logging::set_process_origin(request, workspace);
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
            vlie_lsp::logging::Stderr.write_all(record)?;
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
    vlie_lsp::logging::is_unscoped_panic(metadata)
        || (required(metadata, phases) && vlie_lsp::logging::is_unscoped())
}

fn stage_span(metadata: &Metadata<'_>) -> bool {
    metadata.is_span()
        && metadata.target() != RECORD_TARGET
        && metadata.fields().field("stage").is_some()
}

/// Installs one subscriber before any engine work. Returns a filter notice
/// for the daemon to repeat to clients sharing its environment.
///
/// `records` is the daemon's log, for a daemon and its workers. It takes the
/// records that no filter drops, such as a session's panic.
pub(crate) fn init(
    mode: LogMode,
    verbose: bool,
    level: Option<vlie_project::config::LogLevel>,
    records: Option<BoxMakeWriter>,
) -> Option<String> {
    let (filter, notice) = if mode == LogMode::Daemon {
        vlie::logging::daemon_filter(level, verbose)
    } else {
        vlie::logging::filter("warn", verbose)
    };
    let phases = std::env::var_os("VLIE_PHASES").is_some();
    let finite = move || match mode {
        LogMode::Cli => true,
        LogMode::Lsp => false,
        LogMode::Daemon => vlie_lsp::logging::Scope::is_command(),
    };
    // Keep the environment filter outermost so its level hint lets tracing
    // skip disabled call sites without consulting the session scope.
    let stderr = tracing_subscriber::fmt::layer()
        .with_writer(|| vlie_lsp::logging::Stderr)
        .with_ansi(false)
        .with_target(false)
        .without_time()
        .with_filter(dynamic_filter_fn(move |metadata, _| {
            finite()
                && !stage_span(metadata)
                && metadata.target() != RECORD_TARGET
                && metadata.target() != vlie_analysis::PHASE_TARGET
                && !required(metadata, phases)
        }))
        .with_filter(
            filter
                .clone()
                .or(filter_fn(|metadata| metadata.target() == STACK_TARGET)
                    .with_max_level_hint(LevelFilter::WARN)),
        );
    // LSP and daemon records retain their timestamp and target. Finite calls
    // in the daemon still use the same plain format as standalone commands.
    let server = (mode != LogMode::Cli).then(|| {
        tracing_subscriber::fmt::layer()
            .with_writer(|| vlie_lsp::logging::Stderr)
            .with_ansi(false)
            .with_filter(dynamic_filter_fn(move |metadata, _| {
                !finite()
                    && !stage_span(metadata)
                    && metadata.target() != RECORD_TARGET
                    // A panic's message may quote source text.
                    && !(mode == LogMode::Daemon && may_quote_source(metadata, phases))
                    && (metadata.target() == STACK_TARGET
                        || !vlie_lsp::logging::sent_typed(metadata))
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
    let command_stages = tracing_subscriber::fmt::layer()
        .event_format(
            tracing_subscriber::fmt::format()
                .without_time()
                .with_target(false),
        )
        .with_writer(|| vlie_lsp::logging::Stderr)
        .with_ansi(false)
        .with_span_events(FmtSpan::CLOSE)
        .with_filter(dynamic_filter_fn(move |metadata, _| {
            finite() && stage_span(metadata)
        }))
        .with_filter(filter.clone());
    let server_stages = (mode != LogMode::Cli).then(|| {
        tracing_subscriber::fmt::layer()
            .with_writer(|| vlie_lsp::logging::Stderr)
            .with_ansi(false)
            .with_span_events(FmtSpan::CLOSE)
            .with_filter(dynamic_filter_fn(move |metadata, _| {
                !finite()
                    && stage_span(metadata)
                    && !(mode == LogMode::Daemon && may_quote_source(metadata, phases))
            }))
            .with_filter(filter.clone())
    });
    // Preserve the plain driver records even when the environment turns
    // logging off. Exclude these from the ordinary layer to emit them once.
    let command = tracing_subscriber::fmt::layer()
        .with_writer(|| vlie_lsp::logging::Stderr)
        .with_ansi(false)
        .with_target(false)
        .without_time()
        .with_level(false)
        .with_filter(
            dynamic_filter_fn(move |metadata, _| finite() && required(metadata, phases))
                .with_max_level_hint(if phases {
                    LevelFilter::INFO
                } else {
                    LevelFilter::ERROR
                }),
        );
    let client = (mode != LogMode::Cli).then(|| {
        vlie_lsp::logging::ClientLog
            .with_filter(dynamic_filter_fn(move |metadata, _| {
                metadata.target() != STACK_TARGET && !finite()
            }))
            .with_filter(filter)
    });
    let records = records.map(|writer| {
        tracing_subscriber::fmt::layer()
            .with_writer(writer)
            .with_ansi(false)
            .with_filter(
                filter_fn(|metadata| metadata.target() == RECORD_TARGET)
                    .with_max_level_hint(LevelFilter::INFO),
            )
    });
    let subscriber = tracing_subscriber::registry()
        .with(stderr)
        .with(server)
        .with(command_stages.boxed())
        .with(server_stages.boxed())
        .with(command)
        .with(client)
        .with(records);
    if let Err(e) = tracing::subscriber::set_global_default(subscriber) {
        report(format_args!("The log isn't installed: {e}"));
    }
    if let Some(notice) = &notice {
        report(format_args!("{notice}"));
    }
    notice
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use super::*;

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
            let _notice = init(mode, false, None, None);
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
        if std::env::var_os(CHILD).is_some() {
            let _notice = init(LogMode::Cli, false, None, None);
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
                let mut child = std::process::Command::new(std::env::current_exe().unwrap());
                child
                    .args([
                        "--exact",
                        "logging::tests::check_logs_panics_with_and_without_phases",
                        "--nocapture",
                    ])
                    .env(CHILD, "1")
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
                assert_eq!(
                    stderr.contains("startup_stage{stage=\"test\"}: close"),
                    info,
                    "{stderr}"
                );
                assert!(!stderr.contains("ordinary_span"), "{stderr}");
            }
        }
    }

    /// A daemon keeps its records whatever the filter says, and no panic's
    /// message, whether the panic is a session's or nobody's.
    #[test]
    fn records_pass_every_filter_without_a_panic_message() {
        const CHILD: &str = "VLIE_TEST_RECORDS";
        if std::env::var_os(CHILD).is_some() {
            let _notice = init_daemon(false, None);
            let panics = || {
                let _ = vlie_common::isolation::catch(|| panic!("class SecretSource"));
                tracing::error!(
                    target: "vlie_analysis::driver::unit",
                    message = "SecretSource",
                    "analysis panicked"
                );
            };
            panics();
            {
                let scope = vlie_lsp::logging::Scope::new(std::io::sink());
                let _entered = scope.context().enter();
                panics();
            }
            vlie_lsp::logging::set_process_origin("check", "/work/space".into());
            panics();
            crate::daemon::record_stop("the system reports memory pressure", "/work/space");
            return;
        }
        for filter in ["off", "trace"] {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "logging::tests::records_pass_every_filter_without_a_panic_message",
                    "--nocapture",
                ])
                .env(CHILD, "1")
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
            for part in ["workspace=/work/space", "request=\"none\""] {
                assert!(stop.contains(part), "{part}: {stop}");
            }
            for part in ["/work/space", "check", "lsp", "logging.rs:"] {
                assert!(stderr.contains(part), "{part}: {stderr}");
            }
            assert!(!stderr.contains("SecretSource"), "{filter}: {stderr}");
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
