// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Log filter policy shared by the client and engine.

use tracing::level_filters::LevelFilter;
use tracing_subscriber::EnvFilter;

/// Resolves the environment filter and raises its default level for verbose runs.
/// Returns a notice when a directive cannot be parsed.
#[must_use]
pub fn filter(default: &str, verbose: bool) -> (EnvFilter, Option<String>) {
    resolve_filter(default, verbose, None, |key| std::env::var_os(key))
}

/// Resolve the daemon log filter using its explicit level when configured.
#[must_use]
pub fn daemon_filter(
    level: Option<vlie_config::LogLevel>,
    verbose: bool,
) -> (EnvFilter, Option<String>) {
    resolve_filter("warn,vlied::daemon=info", verbose, level, |key| {
        std::env::var_os(key)
    })
}

/// Resolve an explicit level or environment directives, using the supplied
/// environment reader. An explicit level wins over both environment keys.
#[must_use]
pub fn resolve_filter(
    default: &str,
    verbose: bool,
    level: Option<vlie_config::LogLevel>,
    var: impl Fn(&str) -> Option<std::ffi::OsString>,
) -> (EnvFilter, Option<String>) {
    let directive = level.map_or_else(
        || {
            var("VLIE_LOG")
                .or_else(|| var("RUST_LOG"))
                .unwrap_or_default()
        },
        |level| level.as_str().into(),
    );
    filter_for_directive(default, verbose, &directive)
}

fn filter_for_directive(
    default: &str,
    verbose: bool,
    directive: &std::ffi::OsStr,
) -> (EnvFilter, Option<String>) {
    let (mut filter, notice) = match directive.to_str() {
        Some(value) if value.trim().is_empty() => (EnvFilter::new(default), None),
        Some(value) => match EnvFilter::try_new(value) {
            Ok(filter) => (filter, None),
            Err(e) => (
                EnvFilter::new(default),
                Some(format!(
                    "Ignoring the log filter {directive:?}, which doesn't parse: {e}"
                )),
            ),
        },
        None => (
            EnvFilter::new(default),
            Some(format!(
                "Ignoring the log filter {directive:?}, which isn't Unicode"
            )),
        ),
    };
    if verbose {
        let global = filter
            .to_string()
            .split(',')
            .filter_map(|part| part.parse::<LevelFilter>().ok())
            .next_back()
            .unwrap_or(LevelFilter::OFF);
        if global < LevelFilter::INFO {
            filter = filter.add_directive(LevelFilter::INFO.into());
        }
    }
    (filter, notice)
}

/// Install the subscriber for a command executed by the thin client.
pub fn init_local_log(verbose: bool, format: crate::cli::LogFormat) {
    use std::io::Write as _;

    let (filter, notice) = filter("warn", verbose);
    let builder = tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .with_env_filter(filter);
    let result = match format {
        crate::cli::LogFormat::Human => tracing::subscriber::set_global_default(
            builder.with_target(false).without_time().finish(),
        ),
        crate::cli::LogFormat::Json => tracing::subscriber::set_global_default(
            builder
                .json()
                .with_current_span(true)
                .with_span_list(true)
                .finish(),
        ),
    };
    if let Err(error) = result {
        // Re-initializing an already-installed global subscriber logs once.
        let _ = writeln!(std::io::stderr(), "The log isn't installed: {error}");
    }
    if let Some(notice) = notice {
        let _ = writeln!(std::io::stderr(), "{notice}");
    }
    tracing::info!(target: "vlie", "running command");
}
