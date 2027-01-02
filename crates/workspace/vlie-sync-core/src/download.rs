// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reading from a build tool's output which download failed and why.

use std::path::{Path, PathBuf};

use vlie_sync_inputs::hashes::{BuildDiscoverySource, DiskBuildDiscoverySource};

pub use vlie_project_model::download::{DownloadFailure, DownloadFailureKind, listed};

use super::network;
use super::options::{BuildTool, SyncError, SyncOptions};
use super::tool::BuildOutput;

/// What a line that reports a refused proxy says.
const PROXY: &[&str] = &[
    "status code: 407",
    "status code 407",
    "HTTP Status: 407",
    "407 Proxy Authentication Required",
    "Proxy Authentication Required",
    "Unable to tunnel through proxy",
    "HttpHostConnectException: Connect to proxy",
];

/// What a line that reports refused credentials says.
const CREDENTIALS: &[&str] = &[
    "status code: 401",
    "status code 401",
    "HTTP Status: 401",
    "status code: 403",
    "status code 403",
    "HTTP Status: 403",
    "401 Unauthorized",
    "403 Forbidden",
    "Not authorized",
    "Authentication failed",
];

/// What a line that reports an untrusted certificate says.
const CERTIFICATE: &[&str] = &[
    "PKIX path building failed",
    "PKIX path validation failed",
    "unable to find valid certification path",
    "certificate_unknown",
    "SSLHandshakeException",
    "SSLPeerUnverifiedException",
    "CertificateException",
    "doesn't match any of the subject alternative names",
];

/// What a line that reports a missing artifact says.
const NOT_FOUND: &[&str] = &[
    "status code: 404",
    "status code 404",
    "HTTP Status: 404",
    "404 Not Found",
    "Could not find artifact",
];

/// What a line that reports a failed resolution offline says.
const OFFLINE: &[&str] = &[
    "available for offline mode",
    "in offline mode and the artifact",
    "fetching repositories is disabled",
    "--nofetch",
];

/// Maven's words for a goal prefix, such as `help`, whose plugin no
/// repository could give it. Offline, that is a plugin it never downloaded;
/// online, the build may name a prefix that doesn't exist.
const NO_OFFLINE_PLUGIN: &str = "No plugin found for prefix";

/// What a line that reports an unreachable host says, in Maven's resolver,
/// in Gradle's HTTP client, and in a wrapper's `curl` or `wget`.
const UNREACHABLE: &[&str] = &[
    "UnknownHostException",
    "Unknown host",
    "Temporary failure in name resolution",
    "Name or service not known",
    "nodename nor servname provided",
    "Could not resolve host",
    "unable to resolve host",
    "NoRouteToHostException",
    "No route to host",
    "Network is unreachable",
    "ConnectException",
    "Connection refused",
    "Failed to connect to",
    "failed to respond",
    "ConnectTimeoutException",
    "SocketTimeoutException",
    "connect timed out",
    "Connect timed out",
    "Read timed out",
];

/// The kind of failure `line` reports.
fn kind_of(line: &str, proxy_needle: Option<&str>, offline: bool) -> Option<DownloadFailureKind> {
    if line.trim_start().starts_with("WARNING:") {
        return None;
    }
    let says = |words: &[&str]| words.iter().any(|words| line.contains(words));
    // A connection that fails on the way to the proxy names its address.
    let at_proxy = proxy_needle.is_some_and(|needle| line.contains(needle));
    if says(PROXY) || at_proxy && says(UNREACHABLE) {
        Some(DownloadFailureKind::Proxy)
    } else if says(CREDENTIALS) {
        Some(DownloadFailureKind::Credentials)
    } else if says(CERTIFICATE) {
        Some(DownloadFailureKind::Certificate)
    } else if says(OFFLINE) || offline && line.contains(NO_OFFLINE_PLUGIN) {
        Some(DownloadFailureKind::Offline)
    } else if says(UNREACHABLE) {
        Some(DownloadFailureKind::Unreachable)
    } else if says(NOT_FOUND) {
        Some(DownloadFailureKind::NotFound)
    } else {
        None
    }
}

/// The host of the last non-`file://` URL `line` holds, without its user.
fn url_host(line: &str) -> Option<&str> {
    let mut best = None;
    for (idx, _) in line.match_indices("://") {
        let scheme = line[..idx]
            .rsplit(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '+' | '.' | '-'))
            .next()
            .unwrap_or_default();
        if scheme.eq_ignore_ascii_case("file") {
            continue;
        }
        let rest = &line[idx + 3..];
        let authority = rest
            .split(['/', ' ', '\t', '\'', '"', ')', ']', ',', ';', '>', '?'])
            .next()
            .unwrap_or_default();
        let host = authority
            .rsplit_once('@')
            .map_or(authority, |(_, host)| host);
        if !host.is_empty() {
            best = Some(host);
        }
    }
    best
}

/// The host a Java or `curl` unknown-host report names in place of a URL.
fn unknown_host(line: &str) -> Option<&str> {
    let (_, rest) = line
        .split_once("UnknownHostException: ")
        .or_else(|| line.split_once("Could not resolve host: "))?;
    if rest.starts_with("Name or service not known")
        || rest.starts_with("Temporary failure in name resolution")
    {
        return None;
    }
    let name = rest.split([':', ' ']).next()?.trim_end_matches('.');
    (!name.is_empty()).then_some(name)
}

/// A failure as a line reports it: its kind, host and line.
type Report = (DownloadFailureKind, Option<String>, String);

/// Maven Resolver's `ArtifactResolutionException` appends independent
/// repository failures as ` (additional failures: ...)`. Each entry is an
/// artifact coordinate, ` from <repository id>: ` and the cause's message.
/// The entries are joined with `; `, which may also occur inside a cause.
/// Preserve the primary report and each additional repository's own text.
fn maven_reports(line: &str) -> (&str, impl Iterator<Item = &str>) {
    let (primary, additional) = line
        .split_once(" (additional failures: ")
        .unwrap_or((line, ""));
    let mut depth = 1u32;
    let end = additional.char_indices().find_map(|(i, ch)| {
        match ch {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        (depth == 0).then_some(i)
    });
    let mut remaining = &additional[..end.unwrap_or(additional.len())];
    let starts_report = |text: &str| {
        text.split_once(" from ").is_some_and(|(artifact, rest)| {
            artifact.contains(':')
                && !artifact.contains(char::is_whitespace)
                && rest.split_once(": ").is_some_and(|(repository, _)| {
                    !repository.is_empty() && !repository.contains(char::is_whitespace)
                })
        })
    };
    let reports = std::iter::from_fn(move || {
        if remaining.is_empty() {
            return None;
        }
        let boundary = remaining.match_indices("; ").find_map(|(i, separator)| {
            starts_report(&remaining[i + separator.len()..]).then_some((i, separator.len()))
        });
        Some(match boundary {
            Some((i, separator)) => {
                let report = &remaining[..i];
                remaining = &remaining[i + separator..];
                report
            }
            None => std::mem::take(&mut remaining),
        })
    });
    (primary, reports)
}

/// Every download failure the lines of one stream report. A line that names
/// no host takes the one of the report it is nested under, which its deeper
/// indentation shows, and never that of another.
fn read_stream(text: &str, proxy_needle: Option<&str>, offline: bool, found: &mut Vec<Report>) {
    let mut enclosing: Vec<(usize, &str)> = Vec::new();
    let mut previous = "";
    let mut lines = text.lines().peekable();
    while let Some(line) = lines.next() {
        let line = line.strip_prefix("vlie-cause: ").unwrap_or(line);
        let indent = line.len() - line.trim_start().len();
        // Gradle names a missing artifact on the line above the places it
        // searched, and in words a build script's errors use too. Skip local
        // `file:` entries so a remote repository listed after `mavenLocal()`
        // still supplies the host.
        if line.contains("Searched in the following locations") {
            let mut searched = None;
            while let Some(&next) = lines.peek() {
                let next_clean = next.strip_prefix("vlie-cause: ").unwrap_or(next);
                let trimmed = next_clean.trim_start();
                if !trimmed.starts_with("- ") {
                    break;
                }
                lines.next();
                if searched.is_none() {
                    searched = url_host(trimmed);
                }
            }
            found.push((
                DownloadFailureKind::NotFound,
                searched.map(str::to_owned),
                previous.to_owned(),
            ));
            continue;
        }
        previous = line;
        while enclosing.last().is_some_and(|(at, _)| *at >= indent) {
            enclosing.pop();
        }
        let (line, additional) = maven_reports(line);
        let own = url_host(line).or_else(|| unknown_host(line));
        let host = own.or_else(|| enclosing.last().map(|(_, host)| *host));
        if let Some(own) = own {
            enclosing.push((indent, own));
        }
        if let Some(kind) = kind_of(line, proxy_needle, offline) {
            found.push((kind, host.map(str::to_owned), line.to_owned()));
        }
        for report in additional {
            if let Some(kind) = kind_of(report, proxy_needle, offline) {
                let host = url_host(report).or_else(|| unknown_host(report));
                found.push((kind, host.map(str::to_owned), report.to_owned()));
            }
        }
    }
}

/// The download failures `output` reports, one for each kind and host, the
/// most telling kind first.
fn read(output: BuildOutput<'_>, proxy: Option<&str>, offline: bool) -> Vec<Report> {
    let proxy_needle = proxy.map(|address| format!("Connect to {address}"));
    let mut found = Vec::new();
    for stream in [output.stderr, output.stdout] {
        read_stream(
            &String::from_utf8_lossy(stream),
            proxy_needle.as_deref(),
            offline,
            &mut found,
        );
    }
    found.sort_by_key(|(kind, ..)| *kind);
    let named: rustc_hash::FxHashSet<DownloadFailureKind> = found
        .iter()
        .filter(|(_, host, _)| host.is_some())
        .map(|(kind, ..)| *kind)
        .collect();
    let mut seen: rustc_hash::FxHashSet<(DownloadFailureKind, Option<String>)> =
        rustc_hash::FxHashSet::default();
    found.retain(|(kind, host, _)| {
        if host.is_none() && named.contains(kind) {
            return false;
        }
        seen.insert((*kind, host.clone()))
    });
    for (.., line) in &mut found {
        *line = line
            .trim()
            .trim_start_matches("[ERROR]")
            .trim_start_matches("[WARNING]")
            .trim_start()
            .trim_start_matches('>')
            .trim()
            .to_owned();
    }
    found
}

/// The failed downloads `output` of `tool`'s run at `root` reports.
pub fn failures<'a>(
    tool: BuildTool,
    output: impl Into<BuildOutput<'a>>,
    root: &Path,
    options: &SyncOptions,
) -> Vec<DownloadFailure> {
    failures_from(&DiskBuildDiscoverySource, tool, output, root, options)
}

/// Download reports using the supplied network settings observations.
pub fn failures_from<'a>(
    source: &dyn BuildDiscoverySource,
    tool: BuildTool,
    output: impl Into<BuildOutput<'a>>,
    root: &Path,
    options: &SyncOptions,
) -> Vec<DownloadFailure> {
    let environment = options.sync_environment();
    let proxy = network::tool_proxy_from(source, tool, environment, root);
    let reports = read(
        output.into(),
        proxy.as_ref().map(|p| p.address.as_str()),
        options.offline,
    );
    if reports.is_empty() {
        return Vec::new();
    }
    let settings = network::settings_file_from(source, tool, environment, root);
    let trust_store = network::trust_store_source_from(source, tool, environment, root);
    let proxy_file = proxy
        .map(|proxy| PathBuf::from(proxy.source))
        .filter(|path| source.is_file(path));
    reports
        .into_iter()
        .map(|(kind, host, detail)| {
            let set_there = match kind {
                DownloadFailureKind::Proxy => proxy_file.clone(),
                DownloadFailureKind::Certificate => trust_store.clone(),
                _ => None,
            };
            DownloadFailure {
                kind,
                host,
                settings: set_there.or_else(|| settings.clone()),
                detail,
                offline: options.offline,
            }
        })
        .collect()
}

/// [`failures`] as the error of a run that failed, `None` when it names none.
pub fn failure<'a>(
    tool: BuildTool,
    output: impl Into<BuildOutput<'a>>,
    root: &Path,
    options: &SyncOptions,
) -> Option<SyncError> {
    let failures = failures(tool, output, root, options);
    (!failures.is_empty()).then_some(SyncError::Download(failures))
}
