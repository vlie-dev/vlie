// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reading from a build tool's output which download failed and why.

use std::path::{Path, PathBuf};
use std::process::Output;

use serde::{Deserialize, Serialize};

use super::network;
use super::options::{BuildTool, SyncError, SyncOptions};

/// Why a download failed, the most telling first.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadFailureKind {
    /// The proxy refused the request, or couldn't be reached.
    Proxy,
    /// The repository refused the credentials.
    Credentials,
    /// The server's certificate isn't trusted.
    Certificate,
    /// The repository doesn't have the artifact.
    NotFound,
    /// The host couldn't be reached.
    Unreachable,
    /// The sync ran offline and the local caches don't have the artifact.
    Offline,
}

/// A download a build tool couldn't make (REQ-1140). Neither `detail` nor
/// `host` holds a credential.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadFailure {
    /// Why it failed.
    pub kind: DownloadFailureKind,
    /// The host the download was from, when the report names it.
    pub host: Option<String>,
    /// The settings file that decides how the build tool reaches it.
    pub settings: Option<PathBuf>,
    /// The line of the build tool's output that names the failure.
    pub detail: String,
    /// Whether the sync already ran offline.
    pub offline: bool,
}

impl std::fmt::Display for DownloadFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let host = self.host.as_deref().unwrap_or("the repository");
        let file = self.settings.as_deref().map_or_else(
            || "the build tool's settings".to_owned(),
            |path| path.display().to_string(),
        );
        match self.kind {
            DownloadFailureKind::Proxy => write!(
                f,
                "download from {host} failed at the proxy; check the proxy settings in {file}"
            ),
            DownloadFailureKind::Credentials => write!(
                f,
                "download from {host} failed: the credentials were refused; check the \
                 credentials for that repository in {file}"
            ),
            DownloadFailureKind::Certificate => write!(
                f,
                "download from {host} failed: its certificate isn't trusted; add its \
                 certificate authority to the trust store that {file} names"
            ),
            DownloadFailureKind::NotFound => write!(
                f,
                "download from {host} failed: the artifact was not found; check the \
                 repositories and mirrors in {file}"
            ),
            DownloadFailureKind::Unreachable => {
                write!(
                    f,
                    "network required but unavailable: {host} couldn't be reached; "
                )?;
                f.write_str(if self.offline {
                    "build the project once with its own build tool so its dependencies are cached"
                } else {
                    "run `vlie sync --offline` to resolve from the local caches, or build the \
                     project once with its own build tool so its dependencies are cached"
                })?;
                write!(f, ", or check {file}")
            }
            DownloadFailureKind::Offline => write!(
                f,
                "download from {host} not attempted: the build ran offline and the local caches \
                 lack the artifact; {}, or check {file}",
                if self.offline {
                    "build the project once online with its own build tool"
                } else {
                    "turn the build tool's offline mode off"
                }
            ),
        }?;
        write!(f, ": {}", self.detail)
    }
}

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
fn read(output: &Output, proxy: Option<&str>, offline: bool) -> Vec<Report> {
    let proxy_needle = proxy.map(|address| format!("Connect to {address}"));
    let mut found = Vec::new();
    for stream in [&output.stderr, &output.stdout] {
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
pub(super) fn failures(
    tool: BuildTool,
    output: &Output,
    root: &Path,
    options: &SyncOptions,
) -> Vec<DownloadFailure> {
    let environment = options.sync_environment();
    let proxy = network::tool_proxy(tool, environment, root);
    let reports = read(
        output,
        proxy.as_ref().map(|p| p.address.as_str()),
        options.offline,
    );
    if reports.is_empty() {
        return Vec::new();
    }
    let settings = network::settings_file(tool, environment, root);
    let trust_store = network::trust_store_source(tool, environment, root);
    let proxy_file = proxy
        .map(|proxy| PathBuf::from(proxy.source))
        .filter(|source| source.is_file());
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
pub(super) fn failure(
    tool: BuildTool,
    output: &Output,
    root: &Path,
    options: &SyncOptions,
) -> Option<SyncError> {
    let failures = failures(tool, output, root, options);
    (!failures.is_empty()).then_some(SyncError::Download(failures))
}

/// One line for each of `failures`.
pub(super) fn listed(failures: &[DownloadFailure]) -> String {
    let lines: Vec<String> = failures.iter().map(ToString::to_string).collect();
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use std::process::ExitStatus;

    use super::*;

    fn read_lines(text: &str, proxy: Option<&str>) -> (DownloadFailureKind, Option<String>) {
        let output = Output {
            status: ExitStatus::default(),
            stdout: text.as_bytes().to_vec(),
            stderr: Vec::new(),
        };
        let (kind, host, _) = read(&output, proxy, false)
            .into_iter()
            .next()
            .expect("a download failure");
        (kind, host)
    }

    /// REQ-1140: what Maven and Gradle print for each kind of failure.
    #[test]
    fn each_report_has_its_kind_and_host() {
        use DownloadFailureKind as Kind;
        let maven = |tail: &str| {
            format!(
                "[ERROR] Could not transfer artifact a:b:pom:1 from/to private \
                 (https://repo.example/): {tail}"
            )
        };
        let gradle = |tail: &str| {
            format!("   > Could not GET 'https://repo.example/a/b/1/b-1.pom'.\n      > {tail}")
        };
        for (text, kind) in [
            (maven("HTTP Status: 407"), Kind::Proxy),
            (
                gradle("Received status code 407 from server: Proxy Authentication Required"),
                Kind::Proxy,
            ),
            (maven("HTTP Status: 401"), Kind::Credentials),
            (
                gradle("Received status code 401 from server: Unauthorized"),
                Kind::Credentials,
            ),
            (
                maven("status code: 403, reason phrase: Forbidden"),
                Kind::Credentials,
            ),
            (
                maven("(certificate_unknown) PKIX path building failed"),
                Kind::Certificate,
            ),
            (
                gradle("PKIX path building failed: unable to find valid certification path"),
                Kind::Certificate,
            ),
            (
                maven("Connect to repo.example:443 failed: Connection refused"),
                Kind::Unreachable,
            ),
            (
                maven("repo.example:443 failed to respond"),
                Kind::Unreachable,
            ),
            (
                "[ERROR] Could not find artifact a:b:jar:2 in private (https://repo.example/)"
                    .into(),
                Kind::NotFound,
            ),
        ] {
            assert_eq!(
                read_lines(&text, None),
                (kind, Some("repo.example".into())),
                "{text}"
            );
        }
        assert_eq!(
            read_lines(
                "   > Could not find a:b:9.\n     Searched in the following locations:\n       \
                 - https://repo.example/a/b/9/b-9.pom",
                None
            ),
            (Kind::NotFound, Some("repo.example".into()))
        );
        assert_eq!(
            read_lines(
                &maven("Connect to 127.0.0.1:1 [/127.0.0.1] failed: Connection refused"),
                Some("127.0.0.1:1"),
            )
            .0,
            Kind::Proxy
        );
        assert_eq!(
            read_lines(
                "No cached version of a:b:1 available for offline mode.",
                None
            )
            .0,
            Kind::Offline
        );
    }

    /// REQ-1140: each repository keeps its own failure, a line without a URL
    /// takes the host of the report around it only, and no other.
    #[test]
    fn each_failure_keeps_its_own_host() {
        use DownloadFailureKind as Kind;
        let text = "\
* What went wrong:
   > Could not GET 'https://one.example/a.pom'.
      > Received status code 401 from server: Unauthorized
   > Could not GET 'https://two.example/b.pom'.
      > Received status code 407 from server: Proxy Authentication Required
   > Received status code 404 from server
   > java.net.UnknownHostException: three.example: Name or service not known
";
        let output = Output {
            status: ExitStatus::default(),
            stdout: Vec::new(),
            stderr: text.as_bytes().to_vec(),
        };
        let found: Vec<_> = read(&output, None, false)
            .into_iter()
            .map(|(kind, host, _)| (kind, host))
            .collect();
        let host = |name: &str| Some(name.to_owned());
        assert_eq!(
            found,
            [
                (Kind::Proxy, host("two.example")),
                (Kind::Credentials, host("one.example")),
                (Kind::NotFound, None),
                (Kind::Unreachable, host("three.example")),
            ]
        );
    }

    /// REQ-1140: Maven Resolver puts failures from several repositories on
    /// one line. The selected cause keeps its own host, even when a fallback
    /// repository is a local file URL or reports a more severe error.
    #[test]
    fn maven_additional_failures_keep_their_own_hosts() {
        use DownloadFailureKind as Kind;
        let host = |name: &str| Some(name.to_owned());
        let read_reports = |text: &str| {
            let output = Output {
                status: ExitStatus::default(),
                stdout: text.as_bytes().to_vec(),
                stderr: Vec::new(),
            };
            read(&output, None, false)
                .into_iter()
                .map(|(kind, host, _)| (kind, host))
                .collect::<Vec<_>>()
        };
        let primary = "[FATAL] Non-resolvable parent POM for com.acme:app:1.0: Could not transfer \
            artifact com.acme:parent:pom:1.0 from/to private (https://repo.vlie.test/): HTTP Status: 407 \
            (additional failures: com.acme:parent:pom:1.0 from central: Could not find artifact \
            com.acme:parent:pom:1.0 in central (file:///tmp/empty-central); \
            com.acme:parent:pom:1.0 from secondary: Could not transfer artifact com.acme:parent:pom:1.0 \
            from/to secondary (https://secondary.example/): HTTP Status: 401) and 'parent.relativePath' \
            points at no local POM";
        assert_eq!(
            read_reports(primary),
            [
                (Kind::Proxy, host("repo.vlie.test")),
                (Kind::Credentials, host("secondary.example")),
                (Kind::NotFound, None),
            ]
        );
        let reverse = "[ERROR] Could not find artifact a:b:pom:1 in primary (https://first.example/) \
            (additional failures: a:b:pom:1 from private: Could not transfer artifact a:b:pom:1 \
            from/to private (https://private.example/): HTTP Status: 401; reason: Unauthorized; \
            a:b:pom:1 from another: Could not transfer artifact a:b:pom:1 from/to another \
            (https://another.example/): HTTP Status: 401)";
        assert_eq!(
            read_reports(reverse),
            [
                (Kind::Credentials, host("private.example")),
                (Kind::Credentials, host("another.example")),
                (Kind::NotFound, host("first.example")),
            ]
        );
    }

    /// REQ-1140: Maven 3.10 offline on a repository that holds no plugin
    /// only says that it found none for the prefix. Online, the build may
    /// name a prefix that doesn't exist.
    #[test]
    fn an_unresolved_goal_prefix_is_a_download_failure_only_offline() {
        let prefix = "[ERROR] No plugin found for prefix 'help' in the current project and in the \
                      plugin groups [org.apache.maven.plugins, org.codehaus.mojo] available from \
                      the repositories [local (/tmp/repository), central \
                      (https://repo.maven.apache.org/maven2)]\n";
        let output = Output {
            status: ExitStatus::default(),
            stdout: prefix.as_bytes().to_vec(),
            stderr: Vec::new(),
        };
        let root = tempfile::tempdir().expect("a workspace");
        let mut options = SyncOptions::new(root.path().to_path_buf());
        options.offline = true;
        let error = failure(BuildTool::Maven, &output, root.path(), &options);
        assert!(
            matches!(
                &error,
                Some(SyncError::Download(failures))
                    if matches!(
                        failures.as_slice(),
                        [DownloadFailure { kind: DownloadFailureKind::Offline, offline: true, .. }]
                    )
            ),
            "{error:?}"
        );
        options.offline = false;
        let error = failure(BuildTool::Maven, &output, root.path(), &options);
        assert!(error.is_none(), "{error:?}");
    }

    /// REQ-1140: a repository a build tool or its wrapper couldn't reach is
    /// a download failure, and an unrelated failure is none.
    #[test]
    fn an_unreachable_repository_is_a_download_failure() {
        use DownloadFailureKind as Kind;
        let maven = "[INFO] building\n[ERROR] Failed to execute goal on project p: Could not \
                     transfer artifact a:b:pom:1 from/to central: \
                     java.net.UnknownHostException: repo.maven.apache.org\n";
        let central = Some("repo.maven.apache.org".to_owned());
        assert_eq!(
            read_lines(maven, None),
            (Kind::Unreachable, central.clone())
        );
        let curl = "curl: (6) Could not resolve host: repo.maven.apache.org\n";
        assert_eq!(read_lines(curl, None), (Kind::Unreachable, central));
        let wget = "wget: unable to resolve host address 'services.gradle.org'\n";
        assert_eq!(read_lines(wget, None), (Kind::Unreachable, None));
        let output = Output {
            status: ExitStatus::default(),
            stdout: Vec::new(),
            stderr: b"error: cannot find symbol\n".to_vec(),
        };
        assert!(read(&output, None, false).is_empty());
    }

    #[test]
    fn every_kind_has_its_own_message() {
        use DownloadFailureKind as Kind;
        let message = |kind| {
            DownloadFailure {
                kind,
                host: Some("repo.example".into()),
                settings: None,
                detail: String::new(),
                offline: false,
            }
            .to_string()
        };
        let kinds = [
            Kind::Proxy,
            Kind::Credentials,
            Kind::Certificate,
            Kind::NotFound,
            Kind::Unreachable,
            Kind::Offline,
        ];
        let messages: rustc_hash::FxHashSet<String> = kinds.map(message).into_iter().collect();
        assert_eq!(messages.len(), kinds.len());
    }

    #[test]
    fn bazel_404_offline_and_gradle_multiline_search_locations_are_classified() {
        use DownloadFailureKind as Kind;
        assert_eq!(
            read_lines(
                "Error downloading [https://repo.example/a.jar]: GET returned 404 Not Found\n",
                None
            ),
            (Kind::NotFound, Some("repo.example".into()))
        );
        let warn_output = Output {
            status: ExitStatus::default(),
            stdout: b"WARNING: Download from https://mirror.example/a.jar failed: GET returned 404 Not Found\n\
                      WARNING: Repository '@foo' may be out of date because fetching is disabled\n"
                .to_vec(),
            stderr: Vec::new(),
        };
        assert!(read(&warn_output, None, false).is_empty());
        assert_eq!(
            read_lines(
                "ERROR: --nofetch is set and fetching repositories is disabled\n",
                None
            ),
            (Kind::Offline, None)
        );
        let gradle = "\
Could not find com.example:lib:1.0.\n\
Searched in the following locations:\n\
  - file:/home/u/.m2/repository/com/example/lib/1.0/lib-1.0.pom\n\
  - https://maven.corp.example/com/example/lib/1.0/lib-1.0.pom\n";
        assert_eq!(
            read_lines(gradle, None),
            (Kind::NotFound, Some("maven.corp.example".into()))
        );
        assert_eq!(
            unknown_host("java.net.UnknownHostException: Name or service not known"),
            None
        );
    }
}
