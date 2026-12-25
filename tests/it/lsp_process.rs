//! `vlie lsp` as an editor starts it: the real binary over pipes, serving in
//! its own engine process and in the daemon (`SPC-0755`).

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::daemon::{Home, LOG_FILTER};

mod recovery;
mod scheduling;

/// The `file:` URI of absolute `path`, with every byte a URI path can't
/// carry percent-escaped. A Unix path is escaped byte for byte; on Windows the
/// separator becomes `/`.
pub(crate) fn file_uri(path: &std::path::Path) -> String {
    #[cfg(unix)]
    let bytes = std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str()).to_vec();
    #[cfg(windows)]
    let bytes = path
        .to_str()
        .expect("a test path is Unicode")
        .replace('\\', "/")
        .into_bytes();
    let mut uri = String::from("file://");
    if !bytes.starts_with(b"/") {
        uri.push('/');
    }
    for byte in bytes {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' | b':' => {
                uri.push(char::from(byte));
            }
            other => {
                let _ = std::fmt::Write::write_fmt(&mut uri, format_args!("%{other:02X}"));
            }
        }
    }
    uri
}

#[cfg(unix)]
#[test]
fn a_file_uri_escapes_the_bytes_of_the_path() {
    use std::os::unix::ffi::OsStrExt as _;

    let path = std::path::Path::new(std::ffi::OsStr::from_bytes(b"/a b/c\\d\xff%"));
    assert_eq!(file_uri(path), "file:///a%20b/c%5Cd%FF%25");
}

/// How long the server has to exit once its client is gone (REQ-9959).
const EXIT_BOUND: Duration = Duration::from_secs(5);

/// How long a short session may take from start to exit on a loaded
/// machine, the start and its `initialize` included.
const SESSION_BOUND: Duration = Duration::from_secs(60);

/// Runs `test` with a `vlie` that serves without a daemon, and with one that
/// serves in a daemon.
fn with_and_without_daemon(test: impl Fn(&dyn Fn() -> Command)) {
    test(&crate::vlie_command);
    let home = Home::new();
    test(&|| home.vlie());
    assert!(home.answered() > 0, "{}", home.log());
}

/// A started `vlie lsp`, with the messages it writes read on a thread.
pub(crate) struct Server {
    child: Child,
    stdin: Option<ChildStdin>,
    messages: Receiver<Value>,
}

impl Server {
    pub(crate) fn start(vlie: &dyn Fn() -> Command) -> Server {
        Self::start_with_stderr(vlie, Stdio::null())
    }

    fn start_with_stderr(vlie: &dyn Fn() -> Command, stderr: Stdio) -> Server {
        let mut child = vlie()
            .arg("lsp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(stderr)
            .spawn()
            .expect("vlie lsp starts");
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().unwrap();
        let (sender, messages) = channel();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            while let Ok(Some(message)) = read_message(&mut reader) {
                if sender.send(message).is_err() {
                    break;
                }
            }
        });
        Server {
            child,
            stdin,
            messages,
        }
    }

    pub(crate) fn send(&mut self, message: &Value) {
        let body = message.to_string();
        let stdin = self.stdin.as_mut().unwrap();
        write!(stdin, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        stdin.flush().unwrap();
    }

    /// Initialize a session on a one-file workspace, with `process_id` as
    /// the client's process, and start its indexing.
    pub(crate) fn initialize(&mut self, workspace: &std::path::Path, process_id: &Value) {
        self.initialize_with_capabilities(workspace, process_id, &json!({}));
    }

    fn initialize_with_capabilities(
        &mut self,
        workspace: &std::path::Path,
        process_id: &Value,
        capabilities: &Value,
    ) {
        let root = file_uri(workspace);
        self.send(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"processId": process_id, "rootUri": root, "capabilities": capabilities, "trace": "messages"}
        }));
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let message = self
                .messages
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .expect("the server answers initialize");
            if message["id"] == 1 {
                assert!(message["result"]["capabilities"].is_object(), "{message}");
                break;
            }
        }
        self.send(&json!({"jsonrpc": "2.0", "method": "initialized", "params": {}}));
    }

    pub(crate) fn receive_until(&self, mut matches: impl FnMut(&Value) -> bool) -> Value {
        let deadline = Instant::now() + SESSION_BOUND;
        loop {
            let message = self
                .messages
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap();
            if matches(&message) {
                return message;
            }
        }
    }

    /// The exit code, once the process exits within [`EXIT_BOUND`].
    pub(crate) fn exit_code(&mut self) -> i32 {
        wait_within(
            &mut self.child,
            EXIT_BOUND,
            "the server still runs after its client went away,",
        )
        .code()
        .expect("the server exits, not killed")
    }
}

/// The next framed message `reader` holds, or `None` where its input ends
/// between frames. A frame is `Content-Length:` and `Content-Type:` header
/// lines, a blank line and the JSON body the length counts; any other byte
/// is an error, so reading to the end accounts for every byte of the input.
fn read_message(reader: &mut impl BufRead) -> Result<Option<Value>, String> {
    read_message_body(reader)?
        .map(|body| {
            serde_json::from_slice(&body).map_err(|e| format!("a body that isn't JSON: {e}"))
        })
        .transpose()
}

fn read_message_body(reader: &mut impl BufRead) -> Result<Option<Vec<u8>>, String> {
    let mut length = None;
    let mut first = true;
    loop {
        let mut line = String::new();
        let read = reader
            .read_line(&mut line)
            .map_err(|e| format!("unreadable header: {e}"))?;
        if read == 0 {
            if first {
                return Ok(None);
            }
            return Err("the input ends inside a frame's headers".to_owned());
        }
        first = false;
        if line == "\r\n" {
            break;
        }
        let header = line
            .strip_suffix("\r\n")
            .ok_or_else(|| format!("a header line without CRLF: {line:?}"))?;
        if let Some(value) = header.strip_prefix("Content-Length: ") {
            let value = value
                .parse::<usize>()
                .map_err(|e| format!("a bad length {value:?}: {e}"))?;
            length = Some(value);
        } else if !header.starts_with("Content-Type: ") {
            return Err(format!("not a frame header: {line:?}"));
        }
    }
    let length = length.ok_or("a frame without Content-Length")?;
    let mut body = vec![0; length];
    reader
        .read_exact(&mut body)
        .map_err(|e| format!("a body shorter than its length {length}: {e}"))?;
    Ok(Some(body))
}

/// Wait up to `bound` for `child` to exit, killing it and failing with
/// `still` when it runs past the bound.
fn wait_within(child: &mut Child, bound: Duration, still: &str) -> std::process::ExitStatus {
    let deadline = Instant::now() + bound;
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return status;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            panic!("{still} {bound:?} on");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn workspace() -> tempfile::TempDir {
    let workspace = tempfile::tempdir().unwrap();
    std::fs::write(workspace.path().join("A.java"), "class A {}\n").unwrap();
    workspace
}

/// REQ-3681: both server paths advertise the protocol reported by the binary.
#[test]
fn editor_protocol_matches_version_in_daemon_and_oneshot() {
    with_and_without_daemon(|vlie| {
        let output = vlie().args(["version", "--json"]).output().unwrap();
        assert!(output.status.success());
        let version: Value = serde_json::from_slice(&output.stdout).unwrap();
        let mut server = Server::start(vlie);
        let root = workspace();
        server.send(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"processId": null, "rootUri": file_uri(root.path()), "capabilities": {}}
        }));
        let response = server.receive_until(|message| message["id"] == 1);
        let advertised = &response["result"]["capabilities"]["experimental"]["vlie"];
        assert!(advertised["protocol"].is_u64(), "{response}");
        assert_eq!(advertised["protocol"], version["editor_protocol"]);
        assert_eq!(*advertised, version["editor_features"]);
        for list in [
            "requests",
            "notifications",
            "commands",
            "settings",
            "initializationOptions",
            "uriSchemes",
        ] {
            assert!(
                advertised[list]
                    .as_array()
                    .is_some_and(|items| !items.is_empty()),
                "{list}: {advertised}"
            );
        }
        server.send(&json!({"jsonrpc": "2.0", "method": "initialized", "params": {}}));
        server.send(&json!({"jsonrpc": "2.0", "id": 2, "method": "shutdown"}));
        server.receive_until(|message| message["id"] == 2);
        server.send(&json!({"jsonrpc": "2.0", "method": "exit"}));
        assert_eq!(server.exit_code(), 0);
    });
}

/// REQ-8875: both LSP execution paths log the completed workspace scan.
#[test]
fn lsp_logs_bootstrap_stages() {
    with_and_without_daemon(|vlie| {
        let workspace = workspace();
        let root = workspace.path().canonicalize().unwrap();
        // URI input keeps its logical path until discovery canonicalizes it.
        #[cfg(unix)]
        let requested = workspace.path().to_path_buf();
        #[cfg(windows)]
        let requested =
            std::path::PathBuf::from(workspace.path().to_str().unwrap().replace('\\', "/"));
        let log = tempfile::NamedTempFile::new().unwrap();
        let mut server = Server::start_with_stderr(
            &|| {
                let mut command = vlie();
                command.env("VLIE_LOG", "debug");
                command
            },
            Stdio::from(log.reopen().unwrap()),
        );
        server.initialize(&requested, &Value::Null);
        crate::daemon::eventually("the LSP workspace scan was applied", || {
            let stderr = std::fs::read(log.path()).unwrap();
            let stderr = String::from_utf8_lossy(&stderr);
            crate::logging::stage_closed(
                &stderr,
                "apply_workspace_scan",
                "workspace_bootstrap",
                &root,
                1,
            )
        });
        server.send(&json!({"jsonrpc": "2.0", "id": 2, "method": "shutdown"}));
        server.receive_until(|message| message["id"] == 2);
        server.send(&json!({"jsonrpc": "2.0", "method": "exit"}));
        assert_eq!(server.exit_code(), 0);
        let stderr = std::fs::read_to_string(log.path()).unwrap();
        for (name, stage, span_root, count) in [
            ("detect_project", "project_detection", &requested, 0),
            ("discover_workspace", "workspace_bootstrap", &requested, 1),
            ("read_workspace", "workspace_bootstrap", &root, 1),
            ("apply_workspace_scan", "workspace_bootstrap", &root, 1),
            ("walk_source_files", "vfs_scan", &root, 1),
        ] {
            assert!(
                crate::logging::stage_closed(&stderr, name, stage, span_root, count),
                "missing completed {name} span: {stderr}"
            );
        }
        assert!(
            stderr
                .lines()
                .filter(|line| line.contains("close time.busy="))
                .all(|line| line.contains("stage=")),
            "{stderr}"
        );
    });
}

/// REQ-9955: under `VLIE_LOG=trace` the log goes to stderr, and stdout
/// carries only framed protocol messages.
#[test]
fn the_log_goes_to_stderr_and_never_to_stdout() {
    with_and_without_daemon(|vlie| {
        for format in ["human", "json"] {
            let workspace = workspace();
            let root = file_uri(workspace.path());
            let initialize = json!({
                "jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": {"processId": null, "rootUri": root, "capabilities": {}}
            })
            .to_string();
            let exit = json!({"jsonrpc": "2.0", "method": "exit"}).to_string();
            let mut child = vlie()
                .args(["lsp", "--log-format", format])
                .env("VLIE_LOG", "trace")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("vlie lsp starts");
            let mut stdin = child.stdin.take().unwrap();
            for body in [initialize, exit] {
                write!(stdin, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
            }
            stdin.flush().unwrap();
            // Both pipes drain on threads, so a full one never stalls the server.
            let drain = |mut pipe: Box<dyn Read + Send>| {
                std::thread::spawn(move || {
                    let mut bytes = Vec::new();
                    pipe.read_to_end(&mut bytes).unwrap();
                    bytes
                })
            };
            let stdout = drain(Box::new(child.stdout.take().unwrap()));
            let stderr = drain(Box::new(child.stderr.take().unwrap()));
            wait_within(
                &mut child,
                SESSION_BOUND,
                "the server still runs after exit,",
            );
            let stdout = stdout.join().unwrap();
            let stderr = stderr.join().unwrap();
            let stderr = String::from_utf8_lossy(&stderr);
            // The transport logs each message it reads at `trace`.
            assert!(stderr.contains("TRACE"), "the log is on stderr: {stderr}");
            if format == "json" {
                for line in stderr.lines() {
                    let event: Value =
                        serde_json::from_str(line).unwrap_or_else(|e| panic!("{e}: {line}"));
                    assert!(event["fields"].is_object(), "{event}");
                }
            }
            let mut stdout = BufReader::new(stdout.as_slice());
            let mut messages = 0;
            // Frames up to the end of stdout, so no stray byte sits between them.
            while let Some(message) = read_message(&mut stdout)
                .unwrap_or_else(|e| panic!("stdout holds more than framed messages: {e}"))
            {
                assert_eq!(message["jsonrpc"], "2.0", "{message}");
                messages += 1;
            }
            assert!(messages > 0, "the initialize result is on stdout");
        }
    });
}

/// REQ-0932: with the trace off, a routine warning reaches the client once,
/// as a `window/logMessage` of type Warning, and isn't written to stderr,
/// where the client would label it an error.
#[test]
fn a_routine_warning_is_sent_typed_and_kept_off_stderr() {
    with_and_without_daemon(|vlie| {
        let workspace = workspace();
        let root = file_uri(workspace.path());
        let frames = [
            json!({
                "jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": {"processId": null, "rootUri": root, "capabilities": {}}
            }),
            json!({"jsonrpc": "2.0", "method": "initialized", "params": {}}),
            json!({"jsonrpc": "2.0", "method": "vlie/unknownNotification", "params": {}}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "shutdown"}),
            json!({"jsonrpc": "2.0", "method": "exit"}),
        ];
        let mut child = vlie()
            .arg("lsp")
            .env("VLIE_LOG", LOG_FILTER)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("vlie lsp starts");
        let mut stdin = child.stdin.take().unwrap();
        for frame in frames {
            let body = frame.to_string();
            write!(stdin, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        }
        stdin.flush().unwrap();
        let drain = |mut pipe: Box<dyn Read + Send>| {
            std::thread::spawn(move || {
                let mut bytes = Vec::new();
                pipe.read_to_end(&mut bytes).unwrap();
                bytes
            })
        };
        let stdout = drain(Box::new(child.stdout.take().unwrap()));
        let stderr = drain(Box::new(child.stderr.take().unwrap()));
        wait_within(
            &mut child,
            SESSION_BOUND,
            "the server still runs after exit,",
        );
        let stderr = String::from_utf8_lossy(&stderr.join().unwrap()).into_owned();
        let stdout = stdout.join().unwrap();
        let mut stdout = BufReader::new(stdout.as_slice());
        let mut typed = Vec::new();
        while let Some(message) = read_message(&mut stdout).unwrap() {
            assert_ne!(message["method"], "$/logTrace", "{message}");
            if message["method"] == "window/logMessage" {
                typed.push(message);
            }
        }
        assert_eq!(typed.len(), 1, "{typed:?}");
        assert_eq!(typed[0]["params"]["type"], 2, "{:?}", typed[0]);
        assert!(
            !stderr.contains("WARN"),
            "a typed warning stays off stderr: {stderr}"
        );
    });
}

/// REQ-8794, REQ-9959: the server exits with code 1 when its input closes
/// without `exit`, as it does when the editor crashes.
#[test]
fn the_server_exits_when_its_input_closes() {
    with_and_without_daemon(|vlie| {
        let workspace = workspace();
        let mut server = Server::start(vlie);
        server.initialize(workspace.path(), &Value::Null);
        drop(server.stdin.take());
        assert_eq!(server.exit_code(), 1);
    });
}

/// REQ-8794, REQ-9959: the server exits with code 1 when the process
/// `initialize` named as its client exits, though its input stays open.
/// The stand-in client is `sleep`, so the test runs where `sleep` exists.
#[cfg(unix)]
#[test]
fn the_server_exits_when_its_client_process_dies() {
    with_and_without_daemon(|vlie| {
        let workspace = workspace();
        let mut client = Command::new("sleep")
            .arg("60")
            .spawn()
            .expect("a stand-in client process starts");
        let mut server = Server::start(vlie);
        server.initialize(workspace.path(), &json!(client.id()));
        client.kill().unwrap();
        client.wait().unwrap();
        assert_eq!(server.exit_code(), 1);
    });
}

/// REQ-8385: under the filter `bench lsp` sets, the server traces what a
/// full semantic-tokens answer took to compute, named by its result id.
#[test]
fn a_full_token_answer_has_its_computation_time_traced() {
    for format in ["human", "json"] {
        let workspace = workspace();
        let mut server = Server::start(&|| {
            let mut vlie = crate::vlie_command();
            vlie.args(["--log-format", format])
                .env("VLIE_LOG", "warn,vlie_lsp::semantic=debug");
            vlie
        });
        server.initialize(workspace.path(), &Value::Null);
        let file = workspace.path().canonicalize().unwrap().join("A.java");
        let uri = file_uri(&file);
        server.send(&json!({
        "jsonrpc": "2.0", "method": "textDocument/didOpen",
        "params": {"textDocument": {"uri": uri, "languageId": "java", "version": 1, "text": "class A {}\n"}}
    }));
        server.send(&json!({
            "jsonrpc": "2.0", "id": 2, "method": "textDocument/semanticTokens/full",
            "params": {"textDocument": {"uri": uri}}
        }));
        // The line and the answer travel separately, so either may come first.
        let (mut id, mut traced) = (None, Vec::<String>::new());
        let deadline = Instant::now() + SESSION_BOUND;
        let took = loop {
            let message = server
                .messages
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap_or_else(|e| panic!("{e}: id {id:?}, traced {traced:?}"));
            if message["method"] == "$/logTrace" {
                traced.extend(message["params"]["message"].as_str().map(str::to_owned));
            } else if message["id"] == 2 {
                id = message["result"]["resultId"].as_str().map(str::to_owned);
                assert!(id.is_some(), "{message}");
            }
            if let Some(id) = &id {
                let line = format!("DEBUG semantic tokens {id} computed in ");
                if let Some(took) = traced.iter().find_map(|m| m.strip_prefix(&line)) {
                    break took.to_owned();
                }
            }
        };
        let micros = took.strip_suffix(" us").expect("microseconds");
        assert!(micros.parse::<u64>().is_ok(), "{took}");
    }
}

/// REQ-9899: the editor and batch checker share an environment.
#[test]
fn checking_during_an_editor_session_preserves_both_results() {
    with_and_without_daemon(|vlie| {
        let dir = workspace();
        let root = dir.path().canonicalize().unwrap();
        std::fs::write(root.join("B.java"), "class B {").unwrap();
        let check = || {
            vlie()
                .arg("check")
                .arg(&root)
                .args(["--format", "json"])
                .stdout(Stdio::piped())
                .spawn()
                .unwrap()
        };
        let session = |concurrent: bool| {
            let mut server = Server::start(vlie);
            server.initialize(&root, &Value::Null);
            server.receive_until(|message| {
                message["method"] == "$/logTrace"
                    && message["params"]["message"]
                        .as_str()
                        .is_some_and(|text| text.starts_with("indexed"))
            });
            let batch = concurrent.then(check);
            // Let the checker overlap the server's store writes. Request symbols
            // after the usage counts land, since that input change can cancel a
            // query in flight with ContentModified (REQ-9817).
            server.receive_until(|message| {
                message["method"] == "$/logTrace"
                    && message["params"]["message"] == "usage collection finished"
            });
            server.send(&json!({
                "jsonrpc": "2.0", "id": 2, "method": "workspace/symbol", "params": {"query": "A"}
            }));
            let response = server.receive_until(|message| message["id"] == 2);
            let symbols = response["result"].clone();
            let report = batch.map(|child| child.wait_with_output().unwrap());
            server.send(&json!({"jsonrpc":"2.0", "id":3, "method":"shutdown", "params":null}));
            let shutdown = server.receive_until(|message| message["id"] == 3);
            assert!(shutdown.get("error").is_none(), "{shutdown}");
            server.send(&json!({"jsonrpc":"2.0", "method":"exit"}));
            assert_eq!(server.exit_code(), 0);
            assert_eq!(symbols[0]["name"], "A", "{response}");
            (symbols, report)
        };
        let (symbols, report) = session(true);
        let alone = check().wait_with_output().unwrap();
        let report = report.unwrap();
        assert_eq!(alone.status.code(), Some(1));
        assert!(!alone.stdout.is_empty());
        assert_eq!(report.status, alone.status);
        assert_eq!(report.stdout, alone.stdout);
        assert_eq!(symbols, session(false).0);
    });
}

/// REQ-0761: two editors share the daemon's process and nothing of each
/// other's session, whose end leaves the other's alone.
#[test]
fn two_sessions_of_one_daemon_are_apart() {
    let home = Home::new();
    let (one, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    std::fs::write(one.path().join("One.java"), "class One {}\n").unwrap();
    std::fs::write(other.path().join("Other.java"), "class Other {}\n").unwrap();
    let start = |workspace: &std::path::Path| {
        let mut server = Server::start(&|| home.vlie());
        server.initialize(workspace, &Value::Null);
        server.receive_until(|message| {
            message["method"] == "$/logTrace"
                && message["params"]["message"] == "usage collection finished"
        });
        server
    };
    let names = |server: &mut Server, id: u32| {
        server.send(&json!({
            "jsonrpc": "2.0", "id": id, "method": "workspace/symbol", "params": {"query": "O"}
        }));
        let response = server.receive_until(|message| message["id"] == id);
        let symbols = response["result"].as_array().unwrap();
        let names = symbols
            .iter()
            .map(|symbol| symbol["name"].as_str().unwrap().to_owned());
        names.collect::<Vec<_>>()
    };
    let (mut first, mut second) = (start(one.path()), start(other.path()));
    assert_eq!(names(&mut first, 2), ["One"]);
    assert_eq!(names(&mut second, 2), ["Other"]);
    let workers = crate::daemon::process::children(home.only_daemon());
    assert!(workers.is_empty(), "the daemon itself serves both");
    drop(first.stdin.take());
    assert_eq!(first.exit_code(), 1);
    assert_eq!(names(&mut second, 3), ["Other"]);
}

/// How `home`'s daemon runs its sessions: in its own process, and in others.
fn sessions(home: &Home) -> (usize, usize) {
    let log = home.log();
    let count = |by: &str| log.matches(&format!("{by} runs a lsp call")).count();
    (count("this process"), count("a worker"))
}

/// REQ-0768: a session that would run otherwise in the daemon's process gets
/// one that is started as its client asks: with another variable, whichever it
/// is, with a path that is relative to the client's directory, or with another
/// copy of the engine.
#[test]
fn a_session_the_daemon_cannot_stand_in_for_gets_its_own_process() {
    let serve = |mut vlie: Command| {
        let output = vlie.arg("lsp").stdin(Stdio::null()).output().unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
    };
    let home = Home::new();
    serve(home.vlie());
    assert_eq!(sessions(&home), (1, 0), "{}", home.log());
    for (variable, value) in [("SHLVL", "17"), ("VLIE_TEST_IMPORTED", "1")] {
        let mut other = home.vlie();
        other.env(variable, value);
        serve(other);
    }
    assert_eq!(sessions(&home), (1, 2), "{}", home.log());

    // The same build at another place, which can differ all the same.
    let copy = tempfile::tempdir().unwrap();
    let client = crate::vlie_bin();
    for binary in [client.clone().into(), crate::vlied_beside(&client)] {
        std::fs::copy(&binary, copy.path().join(binary.file_name().unwrap())).unwrap();
    }
    let name = std::path::Path::new(&client).file_name().unwrap();
    serve(home.configured(copy.path().join(name)));
    assert_eq!(sessions(&home), (1, 3), "{}", home.log());
    home.only_daemon();

    // Here the daemon has the variable too, but not the directory.
    let home = Home::new();
    for sessions_so_far in 1..=2 {
        let mut relative = home.vlie();
        relative.env("JAVA_HOME", "jdk");
        serve(relative);
        assert_eq!(sessions(&home), (0, sessions_so_far), "{}", home.log());
    }
}

/// REQ-9954: an invalid log filter is reported to the client that set it, by
/// the session that starts the daemon, by the next one in the same process,
/// and by one in a process of its own.
#[test]
fn an_invalid_log_filter_is_reported_to_every_client_that_sets_it() {
    let invalid = |home: &Home, in_the_daemon: bool| {
        let mut child = home
            .vlie()
            .arg("lsp")
            .env("VLIE_LOG", "[")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stderr = BufReader::new(child.stderr.take().unwrap());
        let mut said = String::new();
        stderr.read_line(&mut said).unwrap();
        let workers = crate::daemon::process::children(home.only_daemon());
        assert_eq!(workers.is_empty(), in_the_daemon, "{workers:?}");
        drop(child.stdin.take());
        stderr.read_to_string(&mut said).unwrap();
        child.wait().unwrap();
        assert_eq!(said.matches("Ignoring the log filter").count(), 1, "{said}");
    };
    let home = Home::new();
    invalid(&home, true);
    invalid(&home, true);

    let home = Home::new();
    let mut plain = Server::start(&|| home.vlie());
    plain.initialize(workspace().path(), &Value::Null);
    invalid(&home, false);
}

/// A workspace that threads of its session warn of: it has a dependency that
/// is no archive, and an extension that doesn't load once the workspace is
/// trusted.
fn faulty_workspace() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::write(root.join("broken.jar"), "no archive").unwrap();
    let model = json!({
        "version": 2, "build_system": "gradle",
        "modules": [{
            "id": ":app", "path": ".",
            "source_roots": [{"path": "src", "kind": "source", "language": "java"}],
            "dependencies": [{
                "id": "g:broken:1", "group": "g", "artifact": "broken", "version": "1",
                "path": root.join("broken.jar"), "scope": "compile"
            }]
        }]
    });
    let extension = root.join(".vlie/extensions/faulty");
    std::fs::create_dir_all(&extension).unwrap();
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
    std::fs::write(
        extension.join("vlie-extension.toml"),
        "[extension]\nid = \"faulty\"\nversion = \"0.1.0\"\napi = \">=1.0, <2.0\"\n\
         kinds = [\"plugin\"]\n[plugin]\nentry = \"faulty.star\"\n[enable]\nalways = true\n",
    )
    .unwrap();
    std::fs::write(extension.join("faulty.star"), "def (").unwrap();
    std::fs::create_dir(root.join("src")).unwrap();
    for name in ["A", "B", "C", "D"] {
        let source = format!("import lib.Thing;\nclass {name} {{ Thing thing; }}\n");
        std::fs::write(root.join(format!("src/{name}.java")), source).unwrap();
    }
    dir
}

/// REQ-9956: a warning raised by a thread that works for one of two editors
/// reaches that editor alone, and each hears of a fault that both have, though
/// the process reads the broken archive once for both.
#[test]
fn a_warning_of_a_worker_thread_reaches_its_own_editor_only() {
    let home = Home::new();
    let workspaces = [faulty_workspace(), faulty_workspace()];
    let roots = workspaces
        .each_ref()
        .map(|dir| dir.path().canonicalize().unwrap());
    // An untrusted workspace's extension is skipped, so it raises nothing.
    for root in &roots {
        let granted = home.vlie().args(["trust", "--grant"]).arg(root).output();
        let granted = granted.unwrap();
        assert!(granted.status.success(), "{granted:?}");
    }
    let mut servers = roots.each_ref().map(|root| {
        let mut server = Server::start(&|| home.vlie());
        server.initialize(root, &Value::Null);
        server
    });
    assert_eq!(sessions(&home), (2, 0), "{}", home.log());
    for (server, root) in servers.iter_mut().zip(&roots) {
        let mut warnings = Vec::new();
        let mut read_to = |server: &Server, end: &dyn Fn(&Value) -> bool| {
            server.receive_until(|message| {
                if message["method"] == "window/logMessage" {
                    let text = message["params"]["message"].as_str().unwrap();
                    warnings.push(text.to_owned());
                }
                end(message)
            })
        };
        // A pull before the workspace is indexed is answered empty, and the
        // usage counts are the last input change that can cancel one.
        read_to(server, &|message| {
            message["method"] == "$/logTrace"
                && message["params"]["message"] == "usage collection finished"
        });
        // Analyzes every file, on several threads where there are any. What
        // these raise is sent before the answer to the shutdown.
        server.send(&json!({
            "jsonrpc": "2.0", "id": 2, "method": "workspace/diagnostic",
            "params": {"previousResultIds": []}
        }));
        let pulled = read_to(server, &|message| message["id"] == 2);
        for name in ["A", "B", "C", "D"] {
            let uri = file_uri(&root.join(format!("src/{name}.java")));
            let items = pulled["result"]["items"].as_array().unwrap();
            assert!(items.iter().any(|item| item["uri"] == uri), "{pulled}");
        }
        server.send(&json!({"jsonrpc": "2.0", "id": 3, "method": "shutdown"}));
        read_to(server, &|message| message["id"] == 3);
        for start in ["failed to index ", "extension "] {
            let raised: Vec<_> = warnings.iter().filter(|w| w.starts_with(start)).collect();
            assert_eq!(raised.len(), 1, "{start}: {warnings:#?}");
            let own = root.file_name().unwrap().to_str().unwrap();
            assert!(raised[0].contains(own), "{warnings:#?}");
        }
    }
    let log = home.log();
    assert!(!log.contains("failed to index"), "{log}");
}

/// REQ-8661: the workspace model's warning is sent once through the LSP log.
#[test]
fn an_incomplete_model_warning_reaches_the_editor_once() {
    with_and_without_daemon(|vlie| {
        let workspace = workspace();
        let root = workspace.path();
        let model = json!({
            "version": 2,
            "build_system": "gradle",
            "modules": [{"id": ":app", "path": ".", "source_roots": [{"path": ".", "kind": "source", "language": "java"}]}],
            "failed_builds": [{"path": ".", "error": "fixture dependency unavailable"}]
        });
        std::fs::create_dir(root.join(".vlie")).unwrap();
        std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
        let mut server = Server::start(&|| {
            let mut command = vlie();
            command.env("VLIE_LOG", LOG_FILTER);
            command
        });
        server.initialize(root, &Value::Null);
        let mut warnings = Vec::new();
        let mut read_to = |server: &Server, end: &dyn Fn(&Value) -> bool| {
            server.receive_until(|message| {
                if message["method"] == "window/logMessage"
                    && message["params"]["message"]
                        .as_str()
                        .is_some_and(|text| text.contains("fixture dependency unavailable"))
                {
                    warnings.push(message["params"].clone());
                }
                end(message)
            });
        };
        read_to(&server, &|message| {
            message["method"] == "$/logTrace"
                && message["params"]["message"] == "usage collection finished"
        });
        server.send(&json!({"jsonrpc": "2.0", "id": 2, "method": "shutdown"}));
        read_to(&server, &|message| message["id"] == 2);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert_eq!(warnings[0]["type"], 2, "{warnings:?}");
        assert!(
            warnings[0]["message"]
                .as_str()
                .unwrap()
                .contains("the synced model is incomplete"),
            "{warnings:?}"
        );
        server.send(&json!({"jsonrpc": "2.0", "method": "exit"}));
        assert_eq!(server.exit_code(), 0);
    });
}

/// REQ-9954: a mistake in the environment is reported to the client that made
/// it, whichever process serves it.
#[test]
fn an_invalid_stack_size_is_reported_to_the_client() {
    with_and_without_daemon(|vlie| {
        for _ in 0..2 {
            let output = vlie()
                .arg("lsp")
                .env("VLIE_STACK_SIZE", "bogus")
                .stdin(Stdio::null())
                .output()
                .unwrap();
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert_eq!(stderr.matches("VLIE_STACK_SIZE").count(), 1, "{stderr}");
        }
    });
}

/// REQ-0767: a finite check reads the editor's unsaved revision by default.
#[test]
fn daemon_check_reads_editor_overlay_and_explicit_disk() {
    let home = Home::new();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let mut server = Server::start(&|| home.vlie());
    for (name, saved) in [("A.java", "class A {}"), ("B.kt", "class B")] {
        std::fs::write(root.join(name), saved).unwrap();
    }
    server.initialize(&root, &Value::Null);
    server.receive_until(|message| {
        message["method"] == "$/logTrace"
            && message["params"]["message"] == "usage collection finished"
    });
    for (name, language, buffer) in [
        ("A.java", "java", "class A {"),
        ("B.kt", "kotlin", "class B {"),
    ] {
        let path = root.join(name);
        let uri = file_uri(&path);
        server.send(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": {"textDocument": {"uri": uri, "languageId": language, "version": 1, "text": buffer}}
        }));
        server.receive_until(|message| {
            message["method"] == "textDocument/publishDiagnostics"
                && message["params"]["uri"] == uri
                && message["params"]["diagnostics"]
                    .as_array()
                    .is_some_and(|items| !items.is_empty())
        });
        let check = |disk: bool| {
            let mut command = home.vlie();
            command.args([
                "check",
                "--quiet",
                "--no-sync",
                "--format",
                "json",
                "--file",
            ]);
            command.arg(&path).arg(&root);
            if disk {
                command.arg("--disk");
            }
            command.output().unwrap()
        };
        let overlay = check(false);
        assert_eq!(overlay.status.code(), Some(1), "{overlay:?}");
        assert!(
            String::from_utf8_lossy(&overlay.stdout).contains("\"text_source\":\"overlay\""),
            "{overlay:?}"
        );
        let disk = check(true);
        assert!(disk.status.success(), "{disk:?}");
        assert!(
            String::from_utf8_lossy(&disk.stdout).contains("\"text_source\":\"disk\""),
            "{disk:?}"
        );
        let overlay_again = check(false);
        assert_eq!(overlay_again.stdout, overlay.stdout);
        server.send(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didClose", "params": {"textDocument": {"uri": uri}}
        }));
    }
    server.send(&json!({"jsonrpc": "2.0", "id": 9, "method": "shutdown"}));
    server.receive_until(|message| message["id"] == 9);
    server.send(&json!({"jsonrpc": "2.0", "method": "exit"}));
    assert_eq!(server.exit_code(), 0);
}

/// REQ-0773: the editor's collection is reused through two simultaneous checks.
#[test]
fn editor_and_two_checks_use_one_workspace_slot() {
    let home = Home::new();
    let dir = workspace();
    let root = dir.path().canonicalize().unwrap();
    // Hold the real process-wide permit so the first collection remains in
    // flight while another editor attaches and both CLI requests start.
    let command = home.vlie();
    let cache = command
        .get_envs()
        .find_map(|(name, value)| (name == "XDG_CACHE_HOME").then_some(value).flatten())
        .unwrap();
    let lock_dir = std::path::Path::new(cache).join("vlie/usage-collection");
    std::fs::create_dir_all(&lock_dir).unwrap();
    let key = vlie_common::ContentHash::of_bytes(root.as_os_str().as_encoded_bytes());
    let permit = std::fs::File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(lock_dir.join(format!("{key}.lock")))
        .unwrap();
    permit.lock().unwrap();

    let mut server = Server::start(&|| home.vlie());
    server.initialize(&root, &Value::Null);
    server.receive_until(|message| {
        message["method"] == "$/logTrace"
            && message["params"]["message"]
                .as_str()
                .is_some_and(|text| text.starts_with("indexed "))
    });
    let mut second = Server::start(&|| home.vlie());
    second.initialize(&root, &Value::Null);
    let baseline_started = Instant::now();
    second.send(&json!({"jsonrpc":"2.0","id":6,"method":"vlie/metrics"}));
    let baseline = second.receive_until(|message| {
        assert!(
            !message["params"]["message"]
                .as_str()
                .is_some_and(|text| text.starts_with("indexed ")),
            "{message}"
        );
        message["id"] == 6
    });
    assert_eq!(
        baseline["result"]["availability"], "FullSemantic",
        "{baseline}"
    );
    eprintln!(
        "interactive metrics before finite calls: {:?}",
        baseline_started.elapsed()
    );
    let answered_before = home.answered();
    let check = || {
        home.vlie()
            .args(["check", "--no-sync"])
            .arg(&root)
            .output()
            .unwrap()
    };
    let mut extra_collections = 0;
    std::thread::scope(|scope| {
        let first = scope.spawn(check);
        let other = scope.spawn(check);
        // Interactive requests can pass the writer while the collection and
        // finite calls overlap. The second editor must not start indexing.
        crate::daemon::eventually("both finite calls started", || {
            home.answered() >= answered_before + 2
        });
        let started = Instant::now();
        second.send(&json!({"jsonrpc":"2.0","id":7,"method":"vlie/metrics"}));
        let during = second.receive_until(|message| {
            assert_ne!(message["params"]["message"], "usage collection finished");
            assert!(
                !message["params"]["message"]
                    .as_str()
                    .is_some_and(|text| text.starts_with("indexed ")),
                "{message}"
            );
            message["id"] == 7
        });
        assert_eq!(during["result"]["availability"], "FullSemantic", "{during}");
        eprintln!(
            "interactive metrics during finite calls: {:?}",
            started.elapsed()
        );
        drop(permit);
        for checked in [first.join().unwrap(), other.join().unwrap()] {
            assert!(checked.status.success(), "{checked:?}");
            assert!(
                String::from_utf8_lossy(&checked.stderr).contains("Warm run"),
                "{checked:?}"
            );
        }
    });
    server.receive_until(|message| {
        message["method"] == "$/logTrace"
            && message["params"]["message"] == "usage collection finished"
    });
    let output = home
        .vlie()
        .args(["daemon", "list", "--format", "json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let sessions: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(sessions.as_array().unwrap().len(), 1, "{sessions}");
    // Shut down the secondary connection first. Its trace must contain no
    // separate indexing or usage collection.
    for editor in [&mut second, &mut server] {
        editor.send(&json!({"jsonrpc":"2.0","id":8,"method":"shutdown"}));
        editor.receive_until(|message| {
            if message["method"] == "$/logTrace"
                && message["params"]["message"] == "usage collection finished"
            {
                extra_collections += 1;
            }
            assert!(
                !message["params"]["message"]
                    .as_str()
                    .is_some_and(|text| text.starts_with("indexed ")),
                "{message}"
            );
            message["id"] == 8
        });
        editor.send(&json!({"jsonrpc":"2.0","method":"exit"}));
        assert_eq!(editor.exit_code(), 0);
    }
    assert_eq!(extra_collections, 0);
}

/// REQ-0767: buffers from two editors on one canonical root share the writer.
#[test]
fn two_editors_share_overlay_inputs_and_disk_provenance() {
    let home = Home::new();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let a = root.join("A.java");
    let b = root.join("B.kt");
    std::fs::write(&a, "class A {}").unwrap();
    std::fs::write(&b, "class B").unwrap();
    let mut first = Server::start(&|| home.vlie());
    first.initialize(&root, &Value::Null);
    first.receive_until(|message| {
        message["method"] == "$/logTrace"
            && message["params"]["message"] == "usage collection finished"
    });
    let mut second = Server::start(&|| home.vlie());
    second.initialize(&root.join("."), &Value::Null);
    for (editor, path, language, buffer) in [
        (&mut first, &a, "java", "class A {"),
        (&mut second, &b, "kotlin", "class B {"),
    ] {
        let uri = file_uri(path);
        editor.send(&json!({"jsonrpc":"2.0","method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":uri,"languageId":language,"version":1,"text":buffer}}}));
        editor.receive_until(|message| {
            message["method"] == "textDocument/publishDiagnostics"
                && message["params"]["uri"] == uri
                && message["params"]["diagnostics"]
                    .as_array()
                    .is_some_and(|items| !items.is_empty())
        });
    }
    let check = |disk: bool, worker: bool| {
        let mut command = home.vlie();
        command
            .args(["check", "--quiet", "--no-sync", "--format", "json"])
            .arg(root.join("."));
        if disk {
            command.arg("--disk");
        }
        if worker {
            command.env("VLIE_MEMORY", "1");
        }
        command.output().unwrap()
    };
    let overlay = check(false, false);
    assert_eq!(overlay.status.code(), Some(1), "{overlay:?}");
    let out = String::from_utf8_lossy(&overlay.stdout);
    for path in ["A.java", "B.kt"] {
        assert!(
            out.lines()
                .any(|line| line.contains(&format!("\"file\":\"{path}\""))
                    && line.contains("\"text_source\":\"overlay\"")),
            "{out}"
        );
    }
    for worker in [false, true] {
        let disk = check(true, worker);
        assert!(disk.status.success(), "{disk:?}");
        let out = String::from_utf8_lossy(&disk.stdout);
        for path in ["A.java", "B.kt"] {
            assert!(
                out.lines()
                    .any(|line| line.contains(&format!("\"file\":\"{path}\""))
                        && line.contains("\"text_source\":\"disk\"")),
                "{out}"
            );
        }
    }
    // Watch checks are worker-run and refresh their provenance for each batch.
    let mut watch = home
        .vlie()
        .args([
            "check",
            "--watch",
            "--quiet",
            "--no-sync",
            "--format",
            "json",
        ])
        .arg(&root)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let (send, receive) = channel();
    let stdout = watch.stdout.take().unwrap();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if send.send(line).is_err() {
                break;
            }
        }
    });
    let mut records = Vec::new();
    let deadline = Instant::now() + SESSION_BOUND;
    while records.len() < 2 {
        let line = receive
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap();
        let object: Value = serde_json::from_str(&line).unwrap();
        if object.as_object().is_some_and(|fields| fields.len() == 2)
            && object["text_source"] == "disk"
        {
            records.push(object);
        }
    }
    watch.kill().unwrap();
    watch.wait().unwrap();
    assert_eq!(
        records,
        [
            json!({"file":"A.java","text_source":"disk"}),
            json!({"file":"B.kt","text_source":"disk"}),
        ]
    );

    // A symlinked root still reports paths relative to the physical root.
    #[cfg(unix)]
    {
        let aliases = tempfile::tempdir().unwrap();
        let alias = aliases.path().join("app");
        std::os::unix::fs::symlink(&root, &alias).unwrap();
        let output = home
            .vlie()
            .args(["check", "--quiet", "--no-sync", "--format", "json"])
            .arg(alias)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let rendered = String::from_utf8_lossy(&output.stdout);
        assert!(
            rendered.contains("\"file\":\"A.java\"") && rendered.contains("\"file\":\"B.kt\""),
            "{rendered}"
        );
    }

    first.send(&json!({"jsonrpc":"2.0","id":9,"method":"shutdown"}));
    first.receive_until(|message| message["id"] == 9);
    first.send(&json!({"jsonrpc":"2.0","method":"exit"}));
    assert_eq!(first.exit_code(), 0);
    let still_open = check(false, false);
    assert_eq!(still_open.status.code(), Some(1), "{still_open:?}");
    let out = String::from_utf8_lossy(&still_open.stdout);
    assert!(
        out.contains("\"file\":\"B.kt\"") && out.contains("\"text_source\":\"overlay\""),
        "{out}"
    );
    second.send(&json!({"jsonrpc":"2.0","id":9,"method":"shutdown"}));
    second.receive_until(|message| message["id"] == 9);
    second.send(&json!({"jsonrpc":"2.0","method":"exit"}));
    assert_eq!(second.exit_code(), 0);
}
