// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The engine's process-wide subscriber and command output routing.

use tracing::Metadata;
use tracing::level_filters::LevelFilter;
use tracing_subscriber::Layer as _;
use tracing_subscriber::filter::{FilterExt as _, dynamic_filter_fn, filter_fn};
use tracing_subscriber::layer::SubscriberExt;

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

fn required(metadata: &Metadata<'_>, phases: bool) -> bool {
    (metadata.target().starts_with("vlie_analysis::driver")
        && *metadata.level() == tracing::Level::ERROR)
        || (phases
            && metadata.target() == vlie_analysis::PHASE_TARGET
            && *metadata.level() <= tracing::Level::INFO)
}

/// Installs one subscriber before any engine work. Returns a filter notice
/// for the daemon to repeat to clients sharing its environment.
pub(crate) fn init(mode: LogMode, verbose: bool) -> Option<String> {
    let default = if mode == LogMode::Daemon {
        "warn,vlied::daemon=info"
    } else {
        "warn"
    };
    let (filter, notice) = vlie::logging::filter(default, verbose);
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
    let subscriber = tracing_subscriber::registry()
        .with(stderr)
        .with(server)
        .with(command)
        .with(client);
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
            let _notice = init(mode, false);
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
            let _notice = init(LogMode::Cli, false);
            let stage = "forcing";
            let message = "body failed";
            tracing::error!(target: "vlie_analysis::driver::unit", file = "C.kt", stage, message, "analysis panicked");
            tracing::info!(target: vlie_analysis::PHASE_TARGET, "[phase] estimate");
            tracing::warn!("ordinary warning");
            tracing::info!("ordinary info");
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
            }
        }
    }
}
