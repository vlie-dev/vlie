// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Log filter policy shared by the client and engine.

use tracing::level_filters::LevelFilter;
use tracing_subscriber::EnvFilter;

/// Resolves the environment filter and raises its default level for verbose runs.
/// Returns a notice when a directive cannot be parsed.
#[must_use]
pub fn filter(default: &str, verbose: bool) -> (EnvFilter, Option<String>) {
    filter_with_level(default, verbose, None)
}

/// Resolve the daemon log filter using its explicit level when configured.
#[must_use]
pub fn daemon_filter(
    level: Option<vlie_config::LogLevel>,
    verbose: bool,
) -> (EnvFilter, Option<String>) {
    filter_with_level("warn,vlied::daemon=info", verbose, level)
}

fn filter_with_level(
    default: &str,
    verbose: bool,
    level: Option<vlie_config::LogLevel>,
) -> (EnvFilter, Option<String>) {
    let directive = level.map_or_else(
        || {
            std::env::var_os("VLIE_LOG")
                .or_else(|| std::env::var_os("RUST_LOG"))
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
