// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The log each command installs, on standard error.

use crate::streams::report;

/// Install `vlie sync`'s log: the sync's warnings, and under `--verbose`
/// what it did, as plain lines on stderr beside its progress.
pub(crate) fn install_sync_log(verbose: bool) {
    let level = if verbose {
        tracing::Level::INFO
    } else {
        tracing::Level::WARN
    };
    let subscriber = tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .with_target(false)
        .without_time()
        .with_max_level(level)
        .finish();
    if let Err(e) = tracing::subscriber::set_global_default(subscriber) {
        report(format_args!("The sync's log isn't installed: {e}"));
    }
}

/// Send driver errors to stderr even when phase reporting is disabled.
pub(crate) fn install_check_log() -> bool {
    use tracing_subscriber::filter::Targets;
    use tracing_subscriber::layer::SubscriberExt;

    let stderr = tracing_subscriber::fmt::layer()
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .with_target(false)
        .with_level(false)
        .without_time();
    let phases = std::env::var_os("VLIE_PHASES").is_some();
    let mut filter = Targets::new().with_target("vlie_analysis::driver", tracing::Level::ERROR);
    if phases {
        filter = filter.with_target(vlie_analysis::PHASE_TARGET, tracing::Level::INFO);
    }
    let subscriber = tracing_subscriber::registry().with(filter).with(stderr);
    if let Err(e) = tracing::subscriber::set_global_default(subscriber) {
        report(format_args!("The check log isn't installed: {e}"));
    }
    phases
}

/// What a language server logs unless told otherwise.
pub(crate) const LSP_FILTER: &str = "warn";

/// What the daemon logs unless told otherwise: its sessions' warnings, and
/// when it starts and stops.
pub(crate) const DAEMON_FILTER: &str = "warn,vlied::daemon=info";

/// Install the language server's log: plain text on stderr, because stdout
/// carries the protocol, and every kept event in the client's trace
/// (ADR-0469, REQ-9955, REQ-9956). `VLIE_LOG`, else `RUST_LOG`, holds the
/// filter directive, as REQ-8874 names them, and `default` holds when neither
/// is set or the directive doesn't parse, because a typo in a variable must
/// not stop the editor's server. Returns what to tell the user about such a
/// directive.
#[must_use]
pub(crate) fn install_lsp_log(default: &str) -> Option<String> {
    use tracing_subscriber::EnvFilter;
    use tracing_subscriber::Layer as _;
    use tracing_subscriber::layer::SubscriberExt;

    let directive = std::env::var("VLIE_LOG")
        .or_else(|_| std::env::var("RUST_LOG"))
        .unwrap_or_default();
    let mut notice = None;
    let filter = if directive.trim().is_empty() {
        EnvFilter::new(default)
    } else {
        EnvFilter::try_new(&directive).unwrap_or_else(|e| {
            notice = Some(format!(
                "Ignoring the log filter {directive:?}, which doesn't parse: {e}"
            ));
            EnvFilter::new(default)
        })
    };
    // An event the client receives typed, with its severity, isn't written
    // here too: the client labels every stderr line an error.
    let stderr = tracing_subscriber::fmt::layer()
        .with_writer(|| vlie_lsp::logging::Stderr)
        .with_ansi(false)
        .with_filter(tracing_subscriber::filter::dynamic_filter_fn(
            |metadata, _| {
                !vlie_lsp::logging::Scope::is_command() && !vlie_lsp::logging::sent_typed(metadata)
            },
        ))
        .with_filter(filter.clone());
    // Finite checks print their own status and warnings. Only driver errors
    // enter their log, in the plain format of `install_check_log`.
    let command = tracing_subscriber::fmt::layer()
        .with_writer(|| vlie_lsp::logging::Stderr)
        .with_ansi(false)
        .with_target(false)
        .without_time()
        .with_level(false)
        .with_filter(
            tracing_subscriber::filter::dynamic_filter_fn(|metadata, _| {
                vlie_lsp::logging::Scope::is_command()
                    && metadata.target().starts_with("vlie_analysis::driver")
                    && *metadata.level() == tracing::Level::ERROR
            })
            .with_max_level_hint(tracing::level_filters::LevelFilter::ERROR),
        );
    let subscriber = tracing_subscriber::registry()
        .with(stderr)
        .with(command)
        .with(vlie_lsp::logging::ClientLog.with_filter(filter));
    if let Err(e) = tracing::subscriber::set_global_default(subscriber) {
        report(format_args!(
            "The language server's log isn't installed: {e}"
        ));
    }
    notice
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_logs_panics_with_and_without_phases() {
        // A fresh process exercises the global subscriber used by pool workers
        // and lets us assert on stderr without changing other tests' logging.
        const CHILD: &str = "VLIE_TEST_CHECK_LOG";
        if std::env::var_os(CHILD).is_some() {
            install_check_log();
            let stage = "forcing";
            let message = "body failed";
            tracing::error!(target: "vlie_analysis::driver::unit", file = "C.kt", stage, message, "analysis panicked");
            tracing::info!(target: vlie_analysis::PHASE_TARGET, "[phase] estimate");
            return;
        }
        for phases in [false, true] {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child
                .args([
                    "--exact",
                    "logs::tests::check_logs_panics_with_and_without_phases",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .env_remove("VLIE_PHASES");
            if phases {
                child.env("VLIE_PHASES", "1");
            }
            let output = child.output().unwrap();
            let stderr = String::from_utf8(output.stderr).unwrap();
            assert!(output.status.success(), "{stderr}");
            for detail in ["analysis panicked", "C.kt", "forcing", "body failed"] {
                assert!(stderr.contains(detail), "missing {detail} in {stderr:?}");
            }
            assert_eq!(stderr.contains("[phase] estimate"), phases, "{stderr}");
        }
    }
}
