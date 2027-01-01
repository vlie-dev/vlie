// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! User-scoped release notices, independent of analysis and project data.

use std::fs::{self, OpenOptions};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use semver::Version;
use serde::{Deserialize, Serialize};

/// The release feed. Nightly builds share it: a page has room for the seven
/// that are kept and for more than 20 versioned releases, so nightly builds
/// push none of those out. A larger page nears the limit of [`fetch`].
const RELEASES: &str = "https://api.github.com/repos/vlie-dev/vlie/releases?per_page=30";
const DAY: u64 = 86_400;
/// Bound the decoded release list, including ignored fields such as release notes.
const MAX_RESPONSE_BYTES: u64 = 8 * 1024 * 1024;

/// The private argument used by a detached CLI release worker.
pub const WORKER_ARG: &str = "--release-notice-worker";

/// Whether the environment permits a background release worker.
pub fn environment_enabled() -> bool {
    permitted(|key| std::env::var_os(key).is_some(), || Some(None))
}

/// Port for fetching release-feed JSON bytes without direct network I/O.
pub trait ReleaseTransport: Send + Sync {
    /// Fetch the release-feed payload from `url`, returning `None` on any error.
    fn get_bytes(&self, url: &str, max_bytes: u64) -> Option<Vec<u8>>;
}

/// Port for reading the current Unix timestamp in seconds.
pub trait Clock: Send + Sync {
    /// Seconds elapsed since the Unix epoch.
    fn now_unix_secs(&self) -> Option<u64>;
}

/// Operating-system wall clock adapter for [`Clock`].
#[derive(Copy, Clone, Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_unix_secs(&self) -> Option<u64> {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .map(|d| d.as_secs())
    }
}

/// `ureq`-backed HTTP adapter for [`ReleaseTransport`].
#[derive(Clone, Debug, Default)]
pub struct UreqReleaseTransport {
    proxy: Option<ureq::Proxy>,
}

impl UreqReleaseTransport {
    /// Construct a transport using proxy settings from the process environment.
    pub fn from_env() -> Self {
        Self {
            proxy: ureq::Proxy::try_from_env(),
        }
    }

    /// Construct a transport with an explicit optional proxy.
    pub fn with_proxy(proxy: Option<ureq::Proxy>) -> Self {
        Self { proxy }
    }
}

impl ReleaseTransport for UreqReleaseTransport {
    fn get_bytes(&self, url: &str, max_bytes: u64) -> Option<Vec<u8>> {
        let agent = ureq::Agent::config_builder()
            .proxy(self.proxy.clone())
            .timeout_global(Some(Duration::from_secs(5)))
            .max_redirects(0)
            .user_agent("vlie-release-check")
            .build()
            .new_agent();
        agent
            .get(url)
            .call()
            .ok()?
            .body_mut()
            .with_config()
            .limit(max_bytes)
            .read_to_vec()
            .ok()
    }
}

/// Whether this user's configuration and environment permit a release lookup.
pub fn enabled() -> bool {
    permitted(
        |key| std::env::var_os(key).is_some(),
        || vlie_config::load().ok().map(|config| config.release_check),
    )
}

fn permitted(
    present: impl Fn(&str) -> bool,
    configured: impl FnOnce() -> Option<Option<bool>>,
) -> bool {
    !present("CI")
        && !present("VLIE_NO_RELEASE_CHECK")
        && !present("VLIE_BUNDLED_SERVER")
        && configured().is_some_and(|value| value != Some(false))
}

#[derive(Default, Deserialize, Serialize)]
struct State {
    checked: Option<u64>,
    stable: Option<String>,
    preview: Option<String>,
    notified_stable: Option<String>,
    notified_preview: Option<String>,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
}

fn save(path: &Path, state: &State) -> Option<()> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent()?).ok()?;
    serde_json::to_writer(&mut file, state).ok()?;
    file.persist(path).ok()?;
    Some(())
}

fn parse_releases(body: &[u8]) -> Option<(Option<String>, Option<String>)> {
    let releases: Vec<Release> = serde_json::from_slice(body).ok()?;
    let mut stable: Option<Version> = None;
    let mut preview: Option<Version> = None;
    for release in releases {
        if release.draft {
            continue;
        }
        let Some(version) = release
            .tag_name
            .strip_prefix('v')
            .and_then(|tag| Version::parse(tag).ok())
        else {
            continue;
        };
        if !version.build.is_empty() {
            continue;
        }
        let valid_preview = matches!(version.pre.as_str(), "pre-alpha" | "alpha" | "beta" | "rc");
        let slot = if release.prerelease && valid_preview {
            &mut preview
        } else if !release.prerelease && version.pre.is_empty() {
            &mut stable
        } else {
            continue;
        };
        if slot.as_ref().is_none_or(|old| &version > old) {
            *slot = Some(version);
        }
    }
    Some((
        stable.map(|v| v.to_string()),
        preview.map(|v| v.to_string()),
    ))
}

#[cfg(test)]
fn fetch(url: &str, proxy: Option<ureq::Proxy>) -> Option<(Option<String>, Option<String>)> {
    let transport = UreqReleaseTransport::with_proxy(proxy);
    let body = transport.get_bytes(url, MAX_RESPONSE_BYTES)?;
    parse_releases(&body)
}

fn message(version: &Version, executable: &Path) -> String {
    let tag = format!("v{version}");
    let path = executable.to_string_lossy();
    let command = if path.contains("/.cargo/bin/") || path.contains("\\.cargo\\bin\\") {
        format!(
            "cargo install --locked --git https://github.com/vlie-dev/vlie --tag {tag} vlie vlied"
        )
    } else if path.contains("/Cellar/vlie/")
        || path.contains("/homebrew/bin/")
        || path.contains("/linuxbrew/bin/")
    {
        "brew upgrade vlie".to_owned()
    } else if path.contains("\\scoop\\apps\\vlie\\") {
        "scoop update vlie".to_owned()
    } else if path.contains("\\Microsoft\\WinGet\\") {
        "winget upgrade vlie".to_owned()
    } else if path.contains("/.local/bin/") {
        format!(
            "curl -fsSL https://raw.githubusercontent.com/vlie-dev/vlie/main/install.sh | sh -s -- --version {version}"
        )
    } else if path.contains("\\Programs\\vlie\\") {
        format!(
            "& ([scriptblock]::Create((Invoke-RestMethod https://raw.githubusercontent.com/vlie-dev/vlie/main/install.ps1))) -Version {version}"
        )
    } else {
        format!("Install both binaries from https://github.com/vlie-dev/vlie/releases/tag/{tag}")
    };
    format!(
        "Vlie {version} is available. Changelog: https://github.com/vlie-dev/vlie/releases/tag/{tag}. Upgrade: {command}"
    )
}

fn check(
    dir: &Path,
    lookup: impl FnOnce() -> Option<(Option<String>, Option<String>)>,
    current: &Version,
    executable: &Path,
    now: u64,
    notify: impl FnOnce(String) -> bool,
) -> Option<()> {
    fs::create_dir_all(dir).ok()?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join("release-check.lock"))
        .ok()?;
    let mut lock = fd_lock::RwLock::new(lock);
    let _guard = lock.try_write().ok()?;
    let path = dir.join("release-check.json");
    let mut state: State = fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    if state
        .checked
        .is_none_or(|last| now.saturating_sub(last) >= DAY)
    {
        state.checked = Some(now);
        state.stable = None;
        state.preview = None;
        save(&path, &state)?;
        if let Some((stable, preview)) = lookup() {
            state.stable = stable;
            state.preview = preview;
            save(&path, &state)?;
        }
    }
    let (latest, notified) = if current.pre.is_empty() {
        (&state.stable, &mut state.notified_stable)
    } else {
        (&state.preview, &mut state.notified_preview)
    };
    let version = Version::parse(latest.as_deref()?).ok()?;
    if &version > current
        && notified
            .as_deref()
            .and_then(|tag| Version::parse(tag).ok())
            .is_none_or(|old| version > old)
        && notify(message(&version, executable))
    {
        *notified = latest.clone();
        save(&path, &state)?;
    }
    Some(())
}

/// Run a release check against explicit [`ReleaseTransport`] and [`Clock`]
/// ports, storing state under `dir` and delivering any notice to `notify`.
pub fn check_with(
    dir: &Path,
    transport: &dyn ReleaseTransport,
    clock: &dyn Clock,
    current: &Version,
    executable: &Path,
    notify: impl FnOnce(String) -> bool,
) -> Option<()> {
    let now = clock.now_unix_secs()?;
    check(
        dir,
        || {
            let body = transport.get_bytes(RELEASES, MAX_RESPONSE_BYTES)?;
            parse_releases(&body)
        },
        current,
        executable,
        now,
        notify,
    )
}

/// Check for a release and deliver a notice if the receiver accepts it.
/// Call only on a background worker; all errors are silent.
pub fn check_and_notify(notify: impl FnOnce(String) -> bool) {
    if !enabled() {
        return;
    }
    let Some(dir) = vlie_core::user_config_dir() else {
        return;
    };
    let Ok(current) = Version::parse(env!("CARGO_PKG_VERSION")) else {
        return;
    };
    let Ok(executable) = std::env::current_exe() else {
        return;
    };
    let executable = executable.canonicalize().unwrap_or(executable);
    let transport = UreqReleaseTransport::from_env();
    let _ = check_with(
        &dir,
        &transport,
        &SystemClock,
        &current,
        &executable,
        notify,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    #[test]
    fn release_notice_opt_outs_are_absolute() {
        for key in ["CI", "VLIE_NO_RELEASE_CHECK", "VLIE_BUNDLED_SERVER"] {
            assert!(!permitted(
                |name| name == key,
                || panic!("environment opt-out must short-circuit")
            ));
        }
        assert!(!permitted(|_| false, || Some(Some(false))));
        assert!(!permitted(|_| false, || None));
        assert!(permitted(|_| false, || Some(None)));
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(vlie_config::USER_CONFIG_FILE_NAME),
            "release_check = false",
        )
        .unwrap();
        assert!(!permitted(
            |_| false,
            || vlie_config::load_in(dir.path())
                .ok()
                .map(|config| config.release_check)
        ));
    }

    #[test]
    fn release_notice_upgrade_commands() {
        let version = Version::parse("2.0.0").unwrap();
        for (path, command) in [
            ("/home/user/.cargo/bin/vlied", "cargo install --locked"),
            (
                "/opt/homebrew/Cellar/vlie/1.0.0/bin/vlied",
                "brew upgrade vlie",
            ),
            (
                r"\\?\C:\Users\me\scoop\apps\vlie\current\vlied.exe",
                "scoop update vlie",
            ),
            (
                r"\\?\C:\Users\me\AppData\Local\Microsoft\WinGet\Packages\vlied.exe",
                "winget upgrade vlie",
            ),
            ("/home/user/.local/bin/vlied", "install.sh | sh"),
            (
                r"\\?\C:\Users\me\AppData\Local\Programs\vlie\vlied.exe",
                "install.ps1",
            ),
            ("/opt/vlie/vlied", "Install both binaries from"),
        ] {
            let notice = message(&version, Path::new(path));
            assert!(notice.contains(command), "{path}: {notice}");
            assert!(notice.contains("releases/tag/v2.0.0"));
        }
    }

    #[test]
    fn release_notice_concurrent_check_does_not_wait_for_network() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let dir = tempfile::tempdir().unwrap();
        let current = Version::parse("1.0.0").unwrap();
        std::thread::scope(|scope| {
            let worker = scope.spawn(|| {
                check(
                    dir.path(),
                    || fetch(&url, None),
                    &current,
                    Path::new("vlie"),
                    DAY,
                    |_| panic!("a failed request must be silent"),
                )
            });
            let (socket, _) = listener.accept().unwrap();
            assert!(
                check(
                    dir.path(),
                    || fetch(&url, None),
                    &current,
                    Path::new("vlie"),
                    DAY,
                    |_| { panic!("a competing check must be silent") }
                )
                .is_none()
            );
            drop(socket);
            assert!(worker.join().unwrap().is_none());
            assert_eq!(
                check(
                    dir.path(),
                    || fetch(&url, None),
                    &current,
                    Path::new("vlie"),
                    DAY,
                    |_| { panic!("a failed attempt is not retried that day") }
                ),
                None
            );
        });
    }

    #[test]
    fn failed_notice_delivery_reuses_the_cached_result() {
        let dir = tempfile::tempdir().unwrap();
        let current = Version::parse("1.0.0").unwrap();
        let executable = Path::new("vlie");
        check(
            dir.path(),
            || Some((Some("2.0.0".into()), None)),
            &current,
            executable,
            DAY,
            |_| false,
        )
        .unwrap();
        check(
            dir.path(),
            || panic!("the result is cached"),
            &current,
            executable,
            DAY + 1,
            |notice| {
                assert!(notice.contains("2.0.0"));
                true
            },
        )
        .unwrap();
        check(
            dir.path(),
            || panic!("the result is cached"),
            &current,
            executable,
            DAY + 2,
            |_| panic!("the accepted notice is recorded"),
        )
        .unwrap();
        check(
            dir.path(),
            || Some((Some("3.0.0".into()), None)),
            &current,
            executable,
            2 * DAY,
            |notice| {
                assert!(notice.contains("3.0.0"));
                true
            },
        )
        .unwrap();
    }

    #[test]
    fn release_state_failure_prevents_a_lookup() {
        let dir = tempfile::tempdir().unwrap();
        let current = Version::parse("1.0.0").unwrap();
        let executable = Path::new("vlie");
        let state = dir.path().join("release-check.json");
        fs::create_dir(&state).unwrap();
        assert!(
            check(
                dir.path(),
                || panic!("the attempt must be recorded first"),
                &current,
                executable,
                DAY,
                |_| panic!("no release can be announced")
            )
            .is_none()
        );
    }

    #[test]
    fn oversized_release_response_is_not_a_valid_prefix() {
        let prefix = br#"[{"tag_name":"v2.0.0","draft":false,"prerelease":false}]"#;
        let limit = 8 * 1024 * 1024;
        for (extra, chunked) in [(false, false), (true, false), (false, true), (true, true)] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let server = std::thread::spawn(move || {
                let (mut socket, _) = listener.accept().unwrap();
                let mut reader = std::io::BufReader::new(&mut socket);
                use std::io::BufRead as _;
                loop {
                    let mut line = String::new();
                    assert_ne!(reader.read_line(&mut line).unwrap(), 0);
                    if line == "\r\n" {
                        break;
                    }
                }
                let length = limit + usize::from(extra);
                let mut body = Vec::from(prefix.as_slice());
                body.resize(limit, b' ');
                if extra {
                    body.push(b'!');
                }
                let mut send = || -> std::io::Result<()> {
                    if chunked {
                        write!(
                            socket,
                            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\
                            Connection: close\r\n\r\n"
                        )?;
                        // Separate chunks force the client to enforce the cumulative
                        // decoded byte limit without a Content-Length header.
                        for chunk in body.chunks(64 * 1024) {
                            write!(socket, "{:x}\r\n", chunk.len())?;
                            socket.write_all(chunk)?;
                            socket.write_all(b"\r\n")?;
                        }
                        socket.write_all(b"0\r\n\r\n")
                    } else {
                        write!(
                            socket,
                            "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\
                            Connection: close\r\n\r\n"
                        )?;
                        socket.write_all(&body)
                    }
                };
                let sent = send();
                // The bounded reader can close at the header or anywhere
                // within the oversized body, depending on transport buffering.
                if !extra {
                    sent.unwrap();
                }
            });
            let result = fetch(&url, None);
            server.join().unwrap();
            assert_eq!(
                result,
                (!extra).then(|| (Some("2.0.0".into()), None)),
                "extra={extra}, chunked={chunked}"
            );
        }
    }

    /// Serve one page of `releases` at the feed's query. The thread returns the
    /// request it answered.
    fn serve(releases: Vec<serde_json::Value>) -> (String, std::thread::JoinHandle<String>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let query = RELEASES.split_once('?').unwrap().1;
        let url = format!("http://{}/?{query}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            use std::io::BufRead as _;
            let mut reader = std::io::BufReader::new(&mut socket);
            let mut request = String::new();
            loop {
                let mut line = String::new();
                assert_ne!(reader.read_line(&mut line).unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                request.push_str(&line);
            }
            let body = serde_json::to_string(&releases).unwrap();
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
            request
        });
        (url, server)
    }

    fn release(tag: &str, draft: bool, prerelease: bool) -> serde_json::Value {
        // A release with all its assets takes about this much of the feed.
        let body = "x".repeat(100_000);
        serde_json::json!({
            "tag_name": tag, "draft": draft, "prerelease": prerelease, "body": body,
        })
    }

    #[test]
    fn release_notice_ignores_nightly_builds_and_sees_past_them() {
        let page: usize = RELEASES.rsplit_once('=').unwrap().1.parse().unwrap();
        let mut releases: Vec<_> = (24..=30)
            .map(|day| release(&format!("nightly-202612{day}"), false, true))
            .collect();
        assert_eq!(
            fetch_from(releases.clone()),
            Some((None, None)),
            "a nightly build is no update"
        );
        while releases.len() < page - 2 {
            releases.push(release("v1.0.0", false, false));
        }
        assert!(releases.len() + 2 - 7 >= 20, "20 versioned releases fit");
        releases.push(release("v2.0.0", false, false));
        releases.push(release("v2.1.0-alpha", false, true));
        assert_eq!(
            fetch_from(releases),
            Some((Some("2.0.0".to_owned()), Some("2.1.0-alpha".to_owned())))
        );
    }

    fn fetch_from(releases: Vec<serde_json::Value>) -> Option<(Option<String>, Option<String>)> {
        let (url, server) = serve(releases);
        let newest = fetch(&url, None);
        server.join().unwrap();
        newest
    }

    #[test]
    fn release_notice_uses_channel_and_is_once_per_version() {
        let mut releases = vec![
            release("v2.0.0", false, false),
            release("v3.0.0-beta", false, true),
            release("v9.0.0", true, false),
        ];
        releases.resize_with(30, || release("v1.0.0", false, false));
        let (url, server) = serve(releases);
        let dir = tempfile::tempdir().unwrap();
        let current = Version::parse("1.0.0").unwrap();
        let path = Path::new("/home/user/.cargo/bin/vlie");
        check(
            dir.path(),
            || fetch(&url, None),
            &current,
            path,
            DAY,
            |notice| {
                assert!(notice.contains("2.0.0"));
                assert!(notice.contains("cargo install"));
                true
            },
        )
        .unwrap();
        let request = server.join().unwrap();
        assert!(request.starts_with("GET /?per_page=30 HTTP/1.1"));
        assert!(!request.contains("1.0.0"));
        assert!(!request.to_ascii_lowercase().contains("authorization:"));
        check(
            dir.path(),
            || fetch(&url, None),
            &current,
            path,
            DAY,
            |_| panic!("duplicate notice"),
        )
        .unwrap();
        let preview = Version::parse("1.0.0-alpha").unwrap();
        check(
            dir.path(),
            || fetch(&url, None),
            &preview,
            path,
            DAY,
            |notice| {
                assert!(notice.contains("3.0.0-beta"));
                true
            },
        )
        .unwrap();
    }
}
