// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::io::Write as _;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use semver::Version;
use vlie_release_check::{Clock, ReleaseTransport, UreqReleaseTransport, check_with};

const RELEASES: &str = "https://api.github.com/repos/vlie-dev/vlie/releases?per_page=30";
const DAY: u64 = 86_400;

struct At(u64);
impl Clock for At {
    fn now_unix_secs(&self) -> Option<u64> { Some(self.0) }
}

/// A one-shot transport fixture accepts the expected URL and turns release
/// tags into feed JSON; policy and persistence still run in the public checker.
struct OnceFeed<F>(Mutex<Option<F>>);
impl<F> ReleaseTransport for OnceFeed<F>
where F: FnOnce() -> Option<(Option<String>, Option<String>)> + Send {
    fn get_bytes(&self, url: &str, _: u64) -> Option<Vec<u8>> {
        assert_eq!(url, RELEASES);
        let (stable, preview) = self.0.lock().unwrap().take().expect("only one lookup")()?;
        let body: Vec<_> = [(stable, false), (preview, true)].into_iter().filter_map(|(tag, prerelease)| {
            Some(serde_json::json!({"tag_name": format!("v{}", tag?), "draft": false, "prerelease": prerelease}))
        }).collect();
        Some(serde_json::to_vec(&body).unwrap())
    }
}

fn check_fixture(
    dir: &Path,
    lookup: impl FnOnce() -> Option<(Option<String>, Option<String>)> + Send,
    current: &Version,
    executable: &Path,
    now: u64,
    notify: impl FnOnce(String) -> bool,
) -> Option<()> {
    check_with(dir, &OnceFeed(Mutex::new(Some(lookup))), &At(now), current, executable, notify)
}

/// Redirect only the transport's destination to a local test server. The
/// production HTTP adapter enforces its original response bound and performs
/// the network I/O; no actual public release server is contacted.
struct LocalFeed<'a> {
    url: &'a str,
    received: AtomicBool,
}
impl<'a> LocalFeed<'a> {
    fn new(url: &'a str) -> Self { Self { url, received: AtomicBool::new(false) } }
}
impl ReleaseTransport for LocalFeed<'_> {
    fn get_bytes(&self, url: &str, max_bytes: u64) -> Option<Vec<u8>> {
        assert_eq!(url, RELEASES);
        let body = UreqReleaseTransport::with_proxy(None).get_bytes(self.url, max_bytes);
        self.received.store(body.is_some(), Ordering::Relaxed);
        body
    }
}

fn check_local(
    dir: &Path,
    url: &str,
    current: &Version,
    executable: &Path,
    now: u64,
    notify: impl FnOnce(String) -> bool,
) -> Option<()> {
    check_with(dir, &LocalFeed::new(url), &At(now), current, executable, notify)
}

/// Read the persisted release choices the public check produced, distinguishing
/// a successful empty feed from an oversized or failed HTTP response.
fn fetch(url: &str) -> Option<(Option<String>, Option<String>)> {
    let dir = tempfile::tempdir().unwrap();
    let transport = LocalFeed::new(url);
    let _ = check_with(dir.path(), &transport, &At(DAY), &Version::parse("0.0.0").unwrap(), Path::new("vlie"), |_| false);
    if !transport.received.load(Ordering::Relaxed) {
        return None;
    }
    let state: serde_json::Value = serde_json::from_slice(&fs::read(dir.path().join("release-check.json")).unwrap()).unwrap();
    Some((state["stable"].as_str().map(str::to_owned), state["preview"].as_str().map(str::to_owned)))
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
        let dir = tempfile::tempdir().unwrap();
        check_fixture(dir.path(), || Some((Some(version.to_string()), None)), &Version::parse("1.0.0").unwrap(), Path::new(path), DAY, |notice| {
            assert!(notice.contains(command), "{path}: {notice}");
            assert!(notice.contains("releases/tag/v2.0.0"));
            true
        }).unwrap();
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
            check_local(
                dir.path(),
            &url,
                &current,
                Path::new("vlie"),
                DAY,
                |_| panic!("a failed request must be silent"),
            )
        });
        let (socket, _) = listener.accept().unwrap();
        assert!(
            check_local(
                dir.path(),
            &url,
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
            check_local(
                dir.path(),
            &url,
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
    check_fixture(
        dir.path(),
        || Some((Some("2.0.0".into()), None)),
        &current,
        executable,
        DAY,
        |_| false,
    )
    .unwrap();
    check_fixture(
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
    check_fixture(
        dir.path(),
        || panic!("the result is cached"),
        &current,
        executable,
        DAY + 2,
        |_| panic!("the accepted notice is recorded"),
    )
    .unwrap();
    check_fixture(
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
        check_fixture(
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
        let result = fetch(&url);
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
    let newest = fetch(&url);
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
    check_local(
        dir.path(),
            &url,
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
    check_local(
        dir.path(),
            &url,
        &current,
        path,
        DAY,
        |_| panic!("duplicate notice"),
    )
    .unwrap();
    let preview = Version::parse("1.0.0-alpha").unwrap();
    check_local(
        dir.path(),
            &url,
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
