// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A daemon reached at an address (`SPC-0755`, `REQ-6222`): `--listen` on one
//! side, `VLIE_DAEMON_ADDRESS`, `VLIE_DAEMON_ADDR` or `--daemon-addr` on the
//! other.

use std::ffi::OsString;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};
use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;
use vlie::daemon::{
    CALL_ID, CONTROL_METHOD, Call, Control, ControlReply, Method, Outcome, from_payload, to_payload,
};
use vlie_ipc::{Address, Listener, Message, Token, connect_at};

use super::process::is_running;
use super::{Home, assert_checked, check, eventually, hold, project};

pub(super) const TOKEN: &str = "a test token";

/// A TCP address on the loopback interface that nothing listens on.
pub(crate) fn unused_address() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
    let port = listener.local_addr().expect("its address").port();
    format!("tcp://127.0.0.1:{port}")
}

/// A listener of this process at a loopback address nothing else listens on. Another process can
/// take the port before it is bound, and then the next one is tried.
pub(crate) async fn listen_at_unused_address(token: &str) -> (Listener, String) {
    loop {
        let address = unused_address();
        let parsed = address.parse().expect("an address");
        match Listener::bind_at(&parsed, Token::new(token)).await {
            Err(error) if error.kind() == std::io::ErrorKind::AddrInUse => {}
            bound => return (bound.expect("a listener"), address),
        }
    }
}

/// A client in an environment of its own: another run directory, as in a
/// container, and no local daemon to share.
fn client(address: &str, token: &str) -> (Home, std::process::Command) {
    let home = Home::new();
    let mut vlie = home.vlie();
    vlie.env("VLIE_DAEMON_ADDR", address)
        .env("VLIE_DAEMON_TOKEN", token);
    (home, vlie)
}

/// `directory` without links and, on Windows, without the verbatim prefix, as
/// the shell of a client gives it.
fn resolved(directory: &Path) -> PathBuf {
    let canonical = directory.canonicalize().expect("the directory is there");
    match canonical
        .to_str()
        .and_then(|path| path.strip_prefix(r"\\?\"))
    {
        Some(plain) => PathBuf::from(plain),
        None => canonical,
    }
}

/// Whether `output`, a text or its JSON form, names `path` in some spelling.
fn names(output: &str, path: &Path) -> bool {
    let path = path.to_str().expect("a test path is Unicode");
    [r"\", r"\\", "/"]
        .iter()
        .any(|separator| output.contains(&path.replace('\\', separator)))
}

fn listen(home: &Home, address: &str, token_file: Option<&Path>) -> Output {
    let mut vlie = home.vlie();
    vlie.args(["daemon", "start", "--listen", address]);
    if let Some(file) = token_file {
        vlie.arg("--token-file").arg(file);
    }
    vlie.output().expect("vlie runs")
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// A daemon of `home` that listens at a TCP address, with its token in a file.
fn listening(home: &Home) -> String {
    let token_file = home.dir.path().join("token");
    std::fs::write(&token_file, format!("{TOKEN}\n")).expect("a token file");
    let address = unused_address();
    let started = listen(home, &address, Some(&token_file));
    assert!(started.status.success(), "{started:?}\n{}", home.log());
    address
}

/// With an address set and nothing at it, a command fails, names the address,
/// and neither starts a daemon nor runs without one.
#[test]
fn an_unreachable_address_fails_and_spawns_nothing() {
    let project = project();
    let absent = unused_address();
    let socket = tempfile::tempdir().expect("a directory");
    let socket = format!("unix://{}", socket.path().join("absent.sock").display());
    let pipe = r"npipe://\\.\pipe\vlie-test-absent".to_owned();
    for address in [
        &absent,
        &socket,
        &pipe,
        &"elsewhere:1".to_owned(),
        &String::new(),
    ] {
        let (home, vlie) = client(address, TOKEN);
        let output = check(vlie, project.path());
        assert_eq!(output.status.code(), Some(2), "{address}: {output:?}");
        assert!(output.stdout.is_empty(), "{address}: {output:?}");
        assert!(stderr(&output).contains(address.as_str()), "{output:?}");
        assert!(!home.run_dir().exists(), "{address}");
    }

    let home = Home::new();
    let mut lsp = home.vlie();
    let output = lsp
        .args(["lsp", "--daemon-addr", &absent])
        .env("VLIE_DAEMON_TOKEN", TOKEN)
        .stdin(Stdio::null())
        .output()
        .expect("vlie runs");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    // The full name wins over its alias.
    let (_home, mut vlie) = client("elsewhere:1", TOKEN);
    vlie.env("VLIE_DAEMON_ADDRESS", &absent);
    let named = check(vlie, project.path());
    assert_eq!(named.status.code(), Some(2), "{named:?}");
    assert!(stderr(&named).contains(&absent), "{named:?}");

    let conflict = home
        .vlie()
        .args(["check", "--no-daemon", "--daemon-addr", &absent])
        .output()
        .expect("vlie runs");
    assert_eq!(conflict.status.code(), Some(2), "{conflict:?}");
    assert!(stderr(&conflict).contains("--no-daemon"), "{conflict:?}");
    assert!(!home.run_dir().exists());
}

/// A client that shares no run directory, and has no engine beside it, is
/// answered over TCP by the daemon the host's commands share.
#[test]
fn a_client_over_tcp_shares_the_hosts_daemon() {
    let (host, project) = (Home::new(), project());
    let address = listening(&host);
    let daemon = host.only_daemon();

    let alone = tempfile::tempdir().expect("a directory");
    let copy = alone
        .path()
        .join(format!("vlie{}", std::env::consts::EXE_SUFFIX));
    vlie_test_support::copy_executable(crate::vlie_bin(), &copy).expect("a copy of the client");
    let container = Home::new();
    let mut vlie = container.configured(&copy);
    vlie.env("VLIE_DAEMON_ADDR", &address)
        .env("VLIE_DAEMON_TOKEN", TOKEN);
    assert_checked(&check(vlie, project.path()));
    assert!(!container.run_dir().exists());
    assert_checked(&check(host.vlie(), project.path()));
    assert_eq!(host.only_daemon(), daemon);
    assert_eq!(host.answered(), 2, "{}", host.log());

    // Input travels too.
    let (_elsewhere, mut fmt) = client(&address, TOKEN);
    let mut fmt = fmt
        .args(["fmt", "--stdin", "--language", "java"])
        .current_dir(project.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("vlie runs");
    let mut input = fmt.stdin.take().expect("a piped input");
    input.write_all(b"class   A {}\n").expect("it reads");
    drop(input);
    let formatted = fmt.wait_with_output().expect("it ends");
    assert!(formatted.status.success(), "{formatted:?}");
    assert_eq!(formatted.stdout, b"class A {}\n", "{formatted:?}");

    // A wrong token gets no answer, and nothing runs.
    let (stranger, vlie) = client(&address, "another token");
    let refused = check(vlie, project.path());
    assert_eq!(refused.status.code(), Some(2), "{refused:?}");
    assert!(refused.stdout.is_empty(), "{refused:?}");
    assert!(stderr(&refused).contains(&address), "{refused:?}");
    assert!(!stranger.run_dir().exists());

    // Administration of a daemon elsewhere is not the client's.
    let (_elsewhere, mut administration) = client(&address, TOKEN);
    let administration = administration
        .args(["daemon", "status"])
        .output()
        .expect("vlie runs");
    assert_eq!(administration.status.code(), Some(2), "{administration:?}");

    // Starting it again finds it, and keeps the one daemon.
    let again = listen(&host, &address, Some(&host.dir.path().join("token")));
    assert!(again.status.success(), "{again:?}");
    assert_eq!(host.only_daemon(), daemon);
}

/// A bind-mounted socket, or on Windows a named pipe, serves as the address,
/// to the same user.
#[test]
fn a_client_over_a_named_address_is_answered() {
    let (host, project) = (Home::new(), project());
    #[cfg(unix)]
    let address = format!("unix://{}", host.dir.path().join("shared.sock").display());
    #[cfg(windows)]
    let address = format!(r"npipe://\\.\pipe\vlie-test-{}", std::process::id());
    let started = listen(&host, &address, None);
    assert!(started.status.success(), "{started:?}\n{}", host.log());
    let container = Home::new();
    let mut vlie = container.vlie();
    vlie.env("VLIE_DAEMON_ADDR", &address);
    assert_checked(&check(vlie, project.path()));
    assert!(!container.run_dir().exists());
    assert_eq!(host.answered(), 1, "{}", host.log());
}

/// No TCP address is bound without a token, and a daemon that runs without an
/// address doesn't take one on.
#[test]
fn a_listener_that_cannot_be_is_reported() {
    let home = Home::new();
    let unguarded = listen(&home, "tcp://0.0.0.0:0", None);
    assert!(!unguarded.status.success(), "{unguarded:?}");
    assert!(stderr(&unguarded).contains("token"), "{unguarded:?}");
    assert!(!home.run_dir().exists());

    let started = home
        .vlie()
        .args(["daemon", "start"])
        .output()
        .expect("vlie runs");
    assert!(started.status.success(), "{started:?}");
    let token_file = home.dir.path().join("token");
    std::fs::write(&token_file, TOKEN).expect("a token file");
    let late = listen(&home, &unused_address(), Some(&token_file));
    assert!(!late.status.success(), "{late:?}");
    assert!(stderr(&late).contains("vlie daemon stop"), "{late:?}");
    home.only_daemon();
}

/// `[daemon] address` of the user file names the daemon when no variable and
/// no flag does; `--no-daemon` still runs the command here.
#[test]
fn the_user_configuration_names_the_daemon() {
    let (host, project) = (Home::new(), project());
    let address = listening(&host);
    let container = Home::new();
    let config = container.dir.path().join("config/vlie");
    std::fs::create_dir_all(&config).expect("a configuration directory");
    let name = |address: &str| {
        let text = format!("[daemon]\naddress = '{address}'\n");
        std::fs::write(config.join("config.toml"), text).expect("a user file");
    };
    let vlie = || {
        let mut vlie = container.vlie();
        vlie.env("VLIE_DAEMON_TOKEN", TOKEN);
        vlie
    };

    let absent = unused_address();
    name(&absent);
    let unreachable = check(vlie(), project.path());
    assert_eq!(unreachable.status.code(), Some(2), "{unreachable:?}");
    assert!(stderr(&unreachable).contains(&absent), "{unreachable:?}");
    let mut variable = vlie();
    variable.env("VLIE_DAEMON_ADDR", &address);
    assert_checked(&check(variable, project.path()));
    let mut flag = vlie();
    flag.env("VLIE_DAEMON_ADDR", &absent)
        .args(["--daemon-addr", &address]);
    assert_checked(&check(flag, project.path()));

    name(&address);
    assert_checked(&check(vlie(), project.path()));
    assert_eq!(host.answered(), 3, "{}", host.log());
    let status = vlie()
        .args(["daemon", "status"])
        .output()
        .expect("vlie runs");
    assert_eq!(status.status.code(), Some(2), "{status:?}");
    assert!(!container.run_dir().exists());

    let mut alone = vlie();
    alone.arg("--no-daemon");
    assert_checked(&check(alone, project.path()));
    let mut opted_out = vlie();
    opted_out
        .env("VLIE_DAEMON_ADDR", &absent)
        .env("VLIE_NO_DAEMON", "1");
    assert_checked(&check(opted_out, project.path()));
    assert!(!container.run_dir().exists());
    assert_eq!(host.answered(), 3, "{}", host.log());
}

/// Both sides take the token from `VLIE_DAEMON_TOKEN` or `--token-file`, and
/// the file wins.
#[test]
fn the_token_file_outranks_the_variable_on_both_sides() {
    let project = project();
    let files = tempfile::tempdir().expect("a directory");
    let file = |token: &str| {
        let path = files.path().join(token);
        std::fs::write(&path, token).expect("a token file");
        path
    };
    let (right, wrong) = (file(TOKEN), file("another token"));
    let answered = |address: &str, variable: &str, file: Option<&Path>| {
        let (_home, mut vlie) = client(address, variable);
        if let Some(file) = file {
            vlie.arg("--token-file").arg(file);
        }
        let output = check(vlie, project.path());
        if output.status.code() == Some(2) {
            return false;
        }
        assert_checked(&output);
        true
    };
    for (variable, token_file) in [(TOKEN, None), ("another token", Some(right.as_path()))] {
        let host = Home::new();
        let address = unused_address();
        let mut start = host.vlie();
        start
            .env("VLIE_DAEMON_TOKEN", variable)
            .args(["daemon", "start", "--listen", &address]);
        if let Some(file) = token_file {
            start.arg("--token-file").arg(file);
        }
        let started = start.output().expect("vlie runs");
        assert!(started.status.success(), "{started:?}\n{}", host.log());
        assert!(answered(&address, TOKEN, None));
        assert!(!answered(&address, "another token", None));
        assert!(answered(&address, "another token", Some(&right)));
        assert!(!answered(&address, TOKEN, Some(&wrong)));
    }
}

/// Another daemon that answers the address doesn't make this one serve it.
#[test]
fn an_address_another_daemon_serves_is_not_this_ones() {
    let (first, second) = (Home::new(), Home::new());
    let address = listening(&first);
    let started = second
        .vlie()
        .args(["daemon", "start"])
        .output()
        .expect("vlie runs");
    assert!(started.status.success(), "{started:?}");
    let token_file = first.dir.path().join("token");
    for foreground in [false, true] {
        let mut listen = second.vlie();
        listen
            .args(["daemon", "start", "--listen", &address, "--token-file"])
            .arg(&token_file);
        if foreground {
            listen.arg("--foreground");
        }
        let refused = listen.output().expect("vlie runs");
        assert!(!refused.status.success(), "{refused:?}");
        assert!(stderr(&refused).contains("vlie daemon stop"), "{refused:?}");
    }
    first.only_daemon();
    second.only_daemon();
}

/// A connection to a daemon's address speaks the protocol itself: a call in a
/// directory the daemon doesn't have never starts, and administration is
/// refused there.
#[test]
fn the_daemon_refuses_at_its_address_what_it_cannot_serve() {
    let host = Home::new();
    let address = listening(&host);
    let daemon = host.only_daemon();
    let missing = host.dir.path().join("missing");
    let call = Call {
        request_id: vlie::daemon::RequestId::generate(),
        client_pid: std::process::id(),
        engine: OsString::new(),
        args: vec!["check".into()],
        path_map: Vec::new(),
        directory: missing.into_os_string(),
        environment: Vec::new(),
        umask: None,
        stdout_terminal: false,
        stderr_terminal: false,
        one_stream: false,
        no_release_check: false,
    };
    let outcome: Outcome = request(&address, Method::Command.name(), &call);
    assert!(
        matches!(&outcome, Outcome::Unstarted(reason) if reason.contains("doesn't exist")),
        "{outcome:?}"
    );
    for control in [
        Control::Stop,
        Control::Trace {
            output: host.dir.path().join("trace.json").into_os_string(),
        },
        Control::EditorBuffers {
            process: daemon,
            root: host.dir.path().as_os_str().to_owned(),
        },
    ] {
        let reply: ControlReply = request(&address, CONTROL_METHOD, &control);
        assert!(
            matches!(&reply, ControlReply::Error(reason) if reason.contains("unavailable")),
            "{control:?}: {reply:?}"
        );
    }
    assert_checked_at(&address);
    assert_eq!(host.only_daemon(), daemon);
}

/// The client reports a call the daemon didn't start, and runs nothing.
#[test]
fn a_call_the_daemon_does_not_start_is_reported() {
    const REASON: &str = "the working directory is not here";

    let project = project();
    let runtime = runtime();
    let (listener, address) = runtime.block_on(listen_at_unused_address(TOKEN));
    let daemon = async {
        let incoming = listener.accept().await.expect("a client");
        let mut channel = incoming.handshake().await.expect("a handshake");
        channel.receive().await.expect("a request");
        let outcome = Outcome::Unstarted(REASON.to_owned());
        channel
            .send(&Message::Response {
                id: CALL_ID,
                payload: to_payload(&outcome).expect("a payload"),
            })
            .await
            .expect("the client reads");
        // Kept open until the client has left.
        while matches!(channel.receive().await, Ok(Some(_))) {}
    };
    let (home, vlie) = client(&address, TOKEN);
    let output = std::thread::scope(|scope| {
        let output = scope.spawn(|| check(vlie, project.path()));
        runtime.block_on(daemon);
        output.join().expect("the client ran")
    });
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let report = stderr(&output);
    assert!(
        report.contains(&address) && report.contains(REASON),
        "{report}"
    );
    assert!(!home.run_dir().exists());
}

/// REQ-0763: a client at the address holds the daemon as a local one does, and
/// the daemon leaves once it is gone.
#[test]
fn a_client_at_the_address_holds_off_the_idle_exit() {
    let host = Home::idle_after(Some("5"));
    let address = listening(&host);
    let daemon = host.only_daemon();
    let (_elsewhere, vlie) = client(&address, TOKEN);
    let mut held = hold(vlie, "fmt --stdin at an address");
    std::thread::sleep(Duration::from_secs(8));
    assert!(is_running(daemon), "it left its client: {}", host.log());

    drop(held.stdin.take());
    assert!(held.wait_with_output().expect("it ends").status.success());
    eventually("the daemon leaves", || !is_running(daemon));
}

/// A daemon attached to the terminal listens too.
#[test]
fn a_foreground_daemon_serves_its_address() {
    foreground_daemon_serves_its_address("human", false);
}

#[test]
fn a_json_foreground_daemon_serves_its_address() {
    foreground_daemon_serves_its_address("json", false);
}

/// A foreground daemon accepts JSON logging together with root grants.
#[test]
fn a_json_foreground_daemon_enforces_its_root_grants() {
    foreground_daemon_serves_its_address("json", true);
}

fn foreground_daemon_serves_its_address(format: &str, scoped: bool) {
    let host = Home::new();
    let allowed = project();
    let address = unused_address();
    let mut command = host.vlie();
    command
        .env("VLIE_DAEMON_TOKEN", TOKEN)
        .args(["daemon", "start", "--foreground", "--listen", &address])
        .args(["--log-format", format]);
    if scoped {
        command
            .arg("--allow-root")
            .arg(allowed.path())
            .arg("--token-root")
            .arg(allowed.path());
    }
    let mut foreground = command
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("vlie runs");
    let mut log = BufReader::new(foreground.stderr.take().expect("a piped log"));
    let mut line = String::new();
    while !line.contains("listening at") {
        line.clear();
        let read = log.read_line(&mut line).expect("a log line");
        assert_ne!(read, 0, "the daemon ended early");
    }
    if format == "json" {
        let record: serde_json::Value = serde_json::from_str(&line).expect("a JSON log record");
        assert!(record["level"].is_string(), "{line}");
        assert!(record["fields"].is_object(), "{line}");
    }
    let (_home, mut vlie) = client(&address, TOKEN);
    vlie.current_dir(allowed.path());
    assert_checked(&check(vlie, allowed.path()));
    if scoped {
        let outside = project();
        let (_home, vlie) = client(&address, TOKEN);
        let refused = check(vlie, outside.path());
        assert_eq!(refused.status.code(), Some(2), "{refused:?}");
        assert!(
            stderr(&refused).contains("outside the allowed roots"),
            "{refused:?}"
        );
    }
    let stopped = host
        .vlie()
        .args(["daemon", "stop"])
        .status()
        .expect("vlie runs");
    assert!(stopped.success());
    let mut rest = String::new();
    log.read_to_string(&mut rest).expect("the rest of the log");
    assert!(foreground.wait().expect("it ends").success(), "{rest}");
}

/// Checks a project through `address` from an environment of its own.
fn assert_checked_at(address: &str) {
    let project = project();
    let (_home, vlie) = client(address, TOKEN);
    assert_checked(&check(vlie, project.path()));
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime")
}

/// Sends one request to the daemon at `address` and reads its response.
fn request<T: DeserializeOwned>(address: &str, method: &str, payload: &impl Serialize) -> T {
    let address: Address = address.parse().expect("an address");
    runtime().block_on(async {
        let mut channel = connect_at(&address, "a test", Token::new(TOKEN).as_ref())
            .await
            .expect("the daemon admits the token");
        channel
            .send(&Message::Request {
                id: CALL_ID,
                method: method.to_owned(),
                payload: to_payload(payload).expect("a payload"),
            })
            .await
            .expect("the daemon reads");
        match channel.receive().await.expect("an answer") {
            Some(Message::Response { payload, .. }) => from_payload(&payload).expect("a reply"),
            other => panic!("no response: {other:?}"),
        }
    })
}

mod mapped;
mod mcp;
