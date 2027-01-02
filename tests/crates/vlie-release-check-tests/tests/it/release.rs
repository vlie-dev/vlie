// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::io::Write as _;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use semver::Version;
use vlie_release_check::{
    Clock, FileReleaseStateStore, ReleaseStateStore, ReleaseTransport, SystemClock,
    UreqReleaseTransport, check_with, check_with_store,
};
use vlie_test_mocks::{FakeClock, MemoryReleaseStateStore, MockReleaseTransport};

const RELEASES: &str = "https://api.github.com/repos/vlie-dev/vlie/releases?per_page=30";
const DAY: u64 = 86_400;
const STATE: &str = "release-check.json";

fn version(text: &str) -> Version {
    Version::parse(text).unwrap()
}

/// A feed of releases with these tags, each marked as a preview or not.
fn feed(releases: &[(&str, bool)]) -> MockReleaseTransport {
    let body: Vec<_> = releases
        .iter()
        .map(|(tag, prerelease)| {
            serde_json::json!({"tag_name": tag, "draft": false, "prerelease": prerelease})
        })
        .collect();
    MockReleaseTransport::new(Some(serde_json::to_vec(&body).unwrap()))
}

/// What a check at `now` of the program `current` gives: whether it ran to
/// its end, and the notice, which the user receives.
fn notice_at(
    store: &impl ReleaseStateStore,
    transport: &MockReleaseTransport,
    clock: &FakeClock,
    current: &str,
) -> (bool, Option<String>) {
    let mut notice = None;
    let result = check_with_store(
        store,
        transport,
        clock,
        &version(current),
        Path::new("vlie"),
        |text| {
            notice = Some(text);
            true
        },
    );
    (result.is_some(), notice)
}

/// The version that the notice of a fresh check announces.
fn announced(transport: &MockReleaseTransport, current: &str) -> Option<String> {
    let store = MemoryReleaseStateStore::default();
    let (_, notice) = notice_at(&store, transport, &FakeClock::new(DAY), current);
    let notice = notice?;
    let (version, _) = notice.strip_prefix("Vlie ")?.split_once(" is available")?;
    Some(version.to_owned())
}

/// Redirect only the transport's destination to a local test server. The
/// production HTTP adapter enforces its original response bound and performs
/// the network I/O; no actual public release server is contacted.
struct LocalFeed<'a> {
    url: &'a str,
    received: AtomicBool,
}
impl<'a> LocalFeed<'a> {
    fn new(url: &'a str) -> Self {
        Self {
            url,
            received: AtomicBool::new(false),
        }
    }
}
impl ReleaseTransport for LocalFeed<'_> {
    fn get_bytes(&self, url: &str, max_bytes: u64) -> Option<Vec<u8>> {
        assert_eq!(url, RELEASES);
        let body = UreqReleaseTransport::new(None).get_bytes(self.url, max_bytes);
        self.received.store(body.is_some(), Ordering::Relaxed);
        body
    }
}

fn check_local(
    store: &impl ReleaseStateStore,
    url: &str,
    current: &Version,
    executable: &Path,
    now: u64,
    notify: impl FnOnce(String) -> bool,
) -> Option<()> {
    check_with_store(
        store,
        &LocalFeed::new(url),
        &FakeClock::new(now),
        current,
        executable,
        notify,
    )
}

/// Read the persisted release choices the public check produced, distinguishing
/// a successful empty feed from an oversized or failed HTTP response.
fn fetch(url: &str) -> Option<(Option<String>, Option<String>)> {
    let store = MemoryReleaseStateStore::default();
    let transport = LocalFeed::new(url);
    let _ = check_with_store(
        &store,
        &transport,
        &FakeClock::new(DAY),
        &Version::parse("0.0.0").unwrap(),
        Path::new("vlie"),
        |_| false,
    );
    if !transport.received.load(Ordering::Relaxed) {
        return None;
    }
    let state: serde_json::Value = serde_json::from_slice(&store.published().unwrap()).unwrap();
    Some((
        state["stable"].as_str().map(str::to_owned),
        state["preview"].as_str().map(str::to_owned),
    ))
}

/// Each installer leaves the program at a path of its own, and a notice gives
/// the command of the installer that it finds there.
#[test]
fn release_notice_upgrade_commands() {
    const CARGO: &str = "cargo install --locked --git https://github.com/vlie-dev/vlie \
                         --tag v2.0.0 vlie vlied";
    const SHELL: &str = "curl -fsSL https://raw.githubusercontent.com/vlie-dev/vlie/main/\
                         install.sh | sh -s -- --version 2.0.0";
    const POWER_SHELL: &str = "& ([scriptblock]::Create((Invoke-RestMethod \
                               https://raw.githubusercontent.com/vlie-dev/vlie/main/\
                               install.ps1))) -Version 2.0.0";
    const BY_HAND: &str = "Install both binaries from \
                           https://github.com/vlie-dev/vlie/releases/tag/v2.0.0";
    for (path, command) in [
        ("/home/user/.cargo/bin/vlied", CARGO),
        (r"\\?\C:\Users\me\.cargo\bin\vlied.exe", CARGO),
        (
            "/opt/homebrew/Cellar/vlie/1.0.0/bin/vlied",
            "brew upgrade vlie",
        ),
        ("/opt/homebrew/bin/vlied", "brew upgrade vlie"),
        ("/home/linuxbrew/.linuxbrew/bin/vlied", "brew upgrade vlie"),
        (
            r"\\?\C:\Users\me\scoop\apps\vlie\current\vlied.exe",
            "scoop update vlie",
        ),
        (
            r"\\?\C:\Users\me\AppData\Local\Microsoft\WinGet\Packages\vlied.exe",
            "winget upgrade vlie",
        ),
        ("/home/user/.local/bin/vlied", SHELL),
        (
            r"\\?\C:\Users\me\AppData\Local\Programs\vlie\vlied.exe",
            POWER_SHELL,
        ),
        ("/opt/vlie/vlied", BY_HAND),
        ("/home/user/cargo/bin/vlied", BY_HAND),
        ("/opt/Cellar/other/bin/vlied", BY_HAND),
        ("vlied", BY_HAND),
    ] {
        let store = MemoryReleaseStateStore::default();
        let mut notice = None;
        check_with_store(
            &store,
            &feed(&[("v2.0.0", false)]),
            &FakeClock::new(DAY),
            &version("1.0.0"),
            Path::new(path),
            |text| {
                notice = Some(text);
                true
            },
        )
        .unwrap();
        assert_eq!(
            notice.unwrap(),
            format!(
                "Vlie 2.0.0 is available. Changelog: \
                 https://github.com/vlie-dev/vlie/releases/tag/v2.0.0. Upgrade: {command}"
            ),
            "{path}"
        );
    }
}

#[test]
fn release_notice_concurrent_check_does_not_wait_for_network() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let dir = tempfile::tempdir().unwrap();
    let store = FileReleaseStateStore::new(dir.path());
    let current = Version::parse("1.0.0").unwrap();
    std::thread::scope(|scope| {
        let worker = scope.spawn(|| {
            check_local(&store, &url, &current, Path::new("vlie"), DAY, |_| {
                panic!("a failed request must be silent")
            })
        });
        let (socket, _) = listener.accept().unwrap();
        assert!(
            check_local(&store, &url, &current, Path::new("vlie"), DAY, |_| {
                panic!("a competing check must be silent")
            })
            .is_none()
        );
        drop(socket);
        assert!(worker.join().unwrap().is_none());
        assert_eq!(
            check_local(&store, &url, &current, Path::new("vlie"), DAY, |_| {
                panic!("a failed attempt is not retried that day")
            }),
            None
        );
    });
}

#[test]
fn failed_notice_delivery_reuses_the_cached_result() {
    let store = MemoryReleaseStateStore::default();
    let clock = FakeClock::new(DAY);
    let first = feed(&[("v2.0.0", false)]);
    check_with_store(
        &store,
        &first,
        &clock,
        &version("1.0.0"),
        Path::new("vlie"),
        |_| false,
    )
    .unwrap();
    assert_eq!(first.recorded_urls(), [RELEASES]);

    let unused = feed(&[]);
    clock.advance(1);
    let (finished, notice) = notice_at(&store, &unused, &clock, "1.0.0");
    assert!(finished && notice.unwrap().contains("2.0.0"));
    clock.advance(1);
    // The accepted notice is recorded.
    assert_eq!(notice_at(&store, &unused, &clock, "1.0.0"), (true, None));
    assert_eq!(unused.recorded_urls(), [""; 0], "the result is cached");

    clock.advance(DAY - 2);
    let next = feed(&[("v3.0.0", false)]);
    let (finished, notice) = notice_at(&store, &next, &clock, "1.0.0");
    assert!(finished && notice.unwrap().contains("3.0.0"));
}

/// The attempt is recorded before the lookup, so a user whose state can't be
/// written doesn't ask at each start.
#[test]
fn release_state_failure_prevents_a_lookup() {
    for store in [
        MemoryReleaseStateStore::unavailable(),
        MemoryReleaseStateStore::default().rejecting_writes_after(0),
    ] {
        let transport = feed(&[("v2.0.0", false)]);
        assert_eq!(
            notice_at(&store, &transport, &FakeClock::new(DAY), "1.0.0"),
            (false, None),
        );
        assert!(transport.recorded_urls().is_empty());
        assert!(store.published().is_none());
    }
    // The disk adapter also refuses a directory in place of its state or
    // lock file and a non-directory in place of its root.
    let blocked = tempfile::tempdir().unwrap();
    fs::create_dir(blocked.path().join(STATE)).unwrap();
    let locked = tempfile::tempdir().unwrap();
    fs::create_dir(locked.path().join("release-check.lock")).unwrap();
    let parent = tempfile::tempdir().unwrap();
    let file = parent.path().join("file");
    fs::write(&file, "").unwrap();
    for dir in [blocked.path(), locked.path(), &file] {
        let transport = feed(&[("v2.0.0", false)]);
        assert_eq!(
            notice_at(
                &FileReleaseStateStore::new(dir),
                &transport,
                &FakeClock::new(DAY),
                "1.0.0"
            ),
            (false, None),
            "{}",
            dir.display()
        );
        assert_eq!(transport.recorded_urls(), [""; 0]);
    }
}

/// A failed cache publication keeps the recorded attempt, so the next check
/// does not make another request that day. No unpublished notice is delivered.
#[test]
fn failure_to_publish_a_release_keeps_the_attempt() {
    let store = MemoryReleaseStateStore::default().rejecting_writes_after(1);
    let transport = feed(&[("v2.0.0", false)]);
    let clock = FakeClock::new(DAY);
    assert_eq!(
        notice_at(&store, &transport, &clock, "1.0.0"),
        (false, None)
    );
    let persisted: serde_json::Value = serde_json::from_slice(&store.published().unwrap()).unwrap();
    assert_eq!(persisted["checked"], DAY);
    assert_eq!(persisted["stable"], serde_json::Value::Null);
    clock.advance(1);
    assert_eq!(
        notice_at(&store, &transport, &clock, "1.0.0"),
        (false, None)
    );
    assert_eq!(transport.recorded_urls(), [RELEASES]);
}

/// A clock that gives no time starts nothing, and leaves nothing behind.
#[test]
fn a_check_without_a_time_does_nothing() {
    struct Broken;
    impl Clock for Broken {
        fn now_unix_secs(&self) -> Option<u64> {
            None
        }
    }
    let store = MemoryReleaseStateStore::default();
    let transport = feed(&[("v2.0.0", false)]);
    assert!(
        check_with_store(
            &store,
            &transport,
            &Broken,
            &version("1.0.0"),
            Path::new("vlie"),
            |_| panic!("no lookup, no notice"),
        )
        .is_none()
    );
    assert_eq!(store.attempts(), 0);
    assert!(transport.recorded_urls().is_empty());
    let parent = tempfile::tempdir().unwrap();
    let dir = parent.path().join("vlie");
    let transport = feed(&[("v2.0.0", false)]);
    let result = check_with(
        &dir,
        &transport,
        &Broken,
        &version("1.0.0"),
        Path::new("vlie"),
        |_| panic!("no lookup, no notice"),
    );
    assert!(result.is_none());
    assert_eq!(transport.recorded_urls(), [""; 0]);
    assert!(!dir.exists());
}

#[test]
fn the_system_clock_counts_from_the_epoch() {
    // 2026-01-01, which lies behind every run of this test.
    assert!(SystemClock.now_unix_secs().unwrap() > 1_767_225_600);
}

/// The second check of a day asks nobody, and the day ends to the second.
#[test]
fn a_release_is_looked_up_once_a_day() {
    let store = MemoryReleaseStateStore::default();
    let clock = FakeClock::new(10 * DAY);
    let transport = feed(&[("v1.0.0", false)]);
    for (advance, lookups) in [(0, 1), (0, 1), (DAY - 1, 1), (1, 2), (DAY, 3)] {
        clock.advance(advance);
        let answer = notice_at(&store, &transport, &clock, "1.0.0");
        assert_eq!(answer, (true, None));
        assert_eq!(transport.recorded_urls().len(), lookups, "{advance}");
    }
}

/// A clock that ran ahead and was put right leaves a check in the future,
/// which must not hold the next one back until that day.
#[test]
fn a_check_recorded_in_the_future_is_repeated() {
    let store = MemoryReleaseStateStore::default();
    let transport = feed(&[("v2.0.0", false)]);
    notice_at(&store, &transport, &FakeClock::new(10_000 * DAY), "2.0.0");
    let clock = FakeClock::new(DAY);
    let (_, notice) = notice_at(&store, &transport, &clock, "1.0.0");
    assert!(notice.unwrap().contains("2.0.0"));
    assert_eq!(transport.recorded_urls().len(), 2);
    // The repeated check counts from the right time on.
    notice_at(&store, &transport, &clock, "1.0.0");
    assert_eq!(transport.recorded_urls().len(), 2);
}

/// A state that another program damaged is as good as none.
#[test]
fn a_damaged_state_is_written_anew() {
    for damaged in ["", "{", "[]", "{\"checked\": \"yesterday\"}", "\0"] {
        let store = MemoryReleaseStateStore::with_bytes(damaged.as_bytes());
        let transport = feed(&[("v2.0.0", false)]);
        let clock = FakeClock::new(DAY);
        let (finished, notice) = notice_at(&store, &transport, &clock, "1.0.0");
        assert!(finished && notice.is_some(), "{damaged:?}");
        let state = store.published().unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&state).unwrap(),
            serde_json::json!({
                "checked": DAY,
                "stable": "2.0.0",
                "preview": null,
                "notified_stable": "2.0.0",
                "notified_preview": null,
            })
        );
    }
}

/// An answer that isn't a list of releases gives no notice and isn't asked
/// for again that day.
#[test]
fn a_malformed_answer_is_a_failed_lookup() {
    for body in [
        None,
        Some(&b""[..]),
        Some(b"{\"message\": \"rate limit\"}"),
        Some(b"[{\"tag_name\": \"v2.0.0\"}]"),
        Some(b"[{\"tag_name\": 2, \"draft\": false, \"prerelease\": false}]"),
    ] {
        let store = MemoryReleaseStateStore::default();
        let transport = MockReleaseTransport::new(body.map(<[u8]>::to_vec));
        let clock = FakeClock::new(DAY);
        for _ in 0..2 {
            let answer = notice_at(&store, &transport, &clock, "1.0.0");
            assert_eq!(answer, (false, None), "{body:?}");
        }
        assert_eq!(transport.recorded_urls(), [RELEASES], "{body:?}");
    }
}

/// A tag is a release of a channel when its form and its mark agree.
#[test]
fn only_a_well_formed_release_of_the_channel_is_announced() {
    for (tag, prerelease) in [
        ("2.0.0", false),
        ("vv2.0.0", false),
        ("v2.0", false),
        ("v2.0.0+build.5", false),
        // A mark that contradicts the version.
        ("v2.0.0", true),
        ("v2.0.0-beta", false),
        ("latest", false),
    ] {
        assert_eq!(
            announced(&feed(&[(tag, prerelease)]), "1.0.0"),
            None,
            "{tag} marked {prerelease}"
        );
    }
    for (tag, prerelease) in [
        ("v2.0.0-beta+build.5", true),
        ("v2.0.0", true),
        ("v2.0.0-beta", false),
        ("v2.0.0-beta.1", true),
        ("v2.0.0-nightly", true),
        ("nightly-20261224", true),
    ] {
        assert_eq!(
            announced(&feed(&[(tag, prerelease)]), "1.0.0-alpha"),
            None,
            "{tag} marked {prerelease}"
        );
    }
    for pre in ["pre-alpha", "alpha", "beta", "rc"] {
        let tag = format!("v2.0.0-{pre}");
        assert_eq!(
            announced(&feed(&[(&tag, true)]), "1.0.0-alpha"),
            Some(format!("2.0.0-{pre}"))
        );
    }
}

/// The highest version counts, wherever the feed has it, and only when it is
/// above the running one.
#[test]
fn the_highest_version_above_the_running_one_is_announced() {
    let releases = feed(&[
        ("v1.9.0", false),
        ("v1.10.0", false),
        ("v1.2.0", false),
        ("v2.0.0-alpha", true),
        ("v2.0.0-rc", true),
        ("v2.0.0-beta", true),
    ]);
    for (current, expected) in [
        ("1.0.0", Some("1.10.0")),
        ("1.9.9", Some("1.10.0")),
        ("1.10.0", None),
        ("1.11.0", None),
        ("2.0.0-alpha", Some("2.0.0-rc")),
        ("2.0.0-rc", None),
        ("2.1.0-alpha", None),
    ] {
        assert_eq!(
            announced(&releases, current).as_deref(),
            expected,
            "{current}"
        );
    }
}

/// A version that was announced isn't again, nor is one below it.
#[test]
fn a_withdrawn_release_brings_no_older_notice() {
    let store = MemoryReleaseStateStore::default();
    let clock = FakeClock::new(DAY);
    for (tag, announced) in [
        ("v3.0.0", true),
        ("v2.0.0", false),
        ("v3.0.0", false),
        ("v3.0.1", true),
    ] {
        let (_, notice) = notice_at(&store, &feed(&[(tag, false)]), &clock, "1.0.0");
        assert_eq!(notice.is_some(), announced, "{tag}");
        clock.advance(DAY);
    }
}

/// An error status, a redirect and a server that isn't there are failures,
/// of which the adapter tells only that they are.
#[test]
fn the_http_adapter_gives_nothing_for_a_failed_request() {
    let transport = UreqReleaseTransport::new(None);
    for head in [
        "HTTP/1.1 404 Not Found\r\nContent-Length: 2\r\n\r\n[]",
        "HTTP/1.1 302 Found\r\nLocation: /other\r\nContent-Length: 0\r\n\r\n",
        "not a response\r\n\r\n",
    ] {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            read_request(&mut socket);
            socket.write_all(head.as_bytes()).unwrap();
        });
        let body = transport.get_bytes(&url, 1024);
        server.join().unwrap();
        // A redirect that isn't followed has no body to read a release from.
        assert!(body.is_none_or(|body| body.is_empty()), "{head}");
    }
    assert_eq!(transport.get_bytes("not a url", 1024), None);
}

/// Read a request up to the end of its head.
fn read_request(socket: &mut std::net::TcpStream) -> String {
    use std::io::BufRead as _;
    let mut reader = std::io::BufReader::new(socket);
    let mut request = String::new();
    loop {
        let mut line = String::new();
        assert_ne!(reader.read_line(&mut line).unwrap(), 0);
        if line == "\r\n" {
            return request;
        }
        request.push_str(&line);
    }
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
            read_request(&mut socket);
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
        let request = read_request(&mut socket);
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
    let store = MemoryReleaseStateStore::default();
    let current = Version::parse("1.0.0").unwrap();
    let path = Path::new("/home/user/.cargo/bin/vlie");
    check_local(&store, &url, &current, path, DAY, |notice| {
        assert!(notice.contains("2.0.0"));
        assert!(notice.contains("cargo install"));
        true
    })
    .unwrap();
    let request = server.join().unwrap();
    assert!(request.starts_with("GET /?per_page=30 HTTP/1.1"));
    assert!(!request.contains("1.0.0"));
    assert!(!request.to_ascii_lowercase().contains("authorization:"));
    check_local(&store, &url, &current, path, DAY, |_| {
        panic!("duplicate notice")
    })
    .unwrap();
    let preview = Version::parse("1.0.0-alpha").unwrap();
    check_local(&store, &url, &preview, path, DAY, |notice| {
        assert!(notice.contains("3.0.0-beta"));
        true
    })
    .unwrap();
}
