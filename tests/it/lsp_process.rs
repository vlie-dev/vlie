//! `vlie lsp` as an editor starts it: the real binary over pipes.

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

/// The `file:` URI of absolute `path`, with every byte a URI path can't
/// carry percent-escaped. A Unix path is escaped byte for byte; on Windows the
/// separator becomes `/`.
fn file_uri(path: &std::path::Path) -> String {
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

/// A started `vlie lsp`, with the messages it writes read on a thread.
struct Server {
    child: Child,
    stdin: Option<ChildStdin>,
    messages: Receiver<Value>,
}

impl Server {
    fn start() -> Server {
        Server::start_with(&[])
    }

    /// [`Server::start`] with `env` set for the server's process.
    fn start_with(env: &[(&str, &str)]) -> Server {
        let mut child = Command::new(crate::vlie_bin())
            .arg("lsp")
            .envs(env.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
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

    fn send(&mut self, message: &Value) {
        let body = message.to_string();
        let stdin = self.stdin.as_mut().unwrap();
        write!(stdin, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        stdin.flush().unwrap();
    }

    /// Initialize a session on a one-file workspace, with `process_id` as
    /// the client's process, and start its indexing.
    fn initialize(&mut self, workspace: &std::path::Path, process_id: &Value) {
        let root = file_uri(workspace);
        self.send(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"processId": process_id, "rootUri": root, "capabilities": {}, "trace": "messages"}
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

    fn receive_until(&self, matches: impl Fn(&Value) -> bool) -> Value {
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
    fn exit_code(&mut self) -> i32 {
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
    serde_json::from_slice(&body)
        .map(Some)
        .map_err(|e| format!("a body that isn't JSON: {e}"))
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

/// REQ-9955: under `VLIE_LOG=trace` the log goes to stderr, and stdout
/// carries only framed protocol messages.
#[test]
fn the_log_goes_to_stderr_and_never_to_stdout() {
    let workspace = workspace();
    let root = file_uri(workspace.path());
    let initialize = json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {"processId": null, "rootUri": root, "capabilities": {}}
    })
    .to_string();
    let exit = json!({"jsonrpc": "2.0", "method": "exit"}).to_string();
    let mut child = Command::new(crate::vlie_bin())
        .arg("lsp")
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

/// REQ-0932: with the trace off, a routine warning reaches the client once,
/// as a `window/logMessage` of type Warning, and isn't written to stderr,
/// where the client would label it an error.
#[test]
fn a_routine_warning_is_sent_typed_and_kept_off_stderr() {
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
    let mut child = Command::new(crate::vlie_bin())
        .arg("lsp")
        .env_remove("VLIE_LOG")
        .env_remove("RUST_LOG")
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
}

/// REQ-8794, REQ-9959: the server exits with code 1 when its input closes
/// without `exit`, as it does when the editor crashes.
#[test]
fn the_server_exits_when_its_input_closes() {
    let workspace = workspace();
    let mut server = Server::start();
    server.initialize(workspace.path(), &Value::Null);
    drop(server.stdin.take());
    assert_eq!(server.exit_code(), 1);
}

/// REQ-8794, REQ-9959: the server exits with code 1 when the process
/// `initialize` named as its client exits, though its input stays open.
/// The stand-in client is `sleep`, so the test runs where `sleep` exists.
#[cfg(unix)]
#[test]
fn the_server_exits_when_its_client_process_dies() {
    let workspace = workspace();
    let mut client = Command::new("sleep")
        .arg("60")
        .spawn()
        .expect("a stand-in client process starts");
    let mut server = Server::start();
    server.initialize(workspace.path(), &json!(client.id()));
    client.kill().unwrap();
    client.wait().unwrap();
    assert_eq!(server.exit_code(), 1);
}

/// REQ-8385: under the filter `bench lsp` sets, the server traces what a
/// full semantic-tokens answer took to compute, named by its result id.
#[test]
fn a_full_token_answer_has_its_computation_time_traced() {
    let workspace = workspace();
    let mut server = Server::start_with(&[("VLIE_LOG", "warn,vlie_lsp::semantic=debug")]);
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

/// REQ-9899: the editor and batch checker share an environment.
#[test]
fn checking_during_an_editor_session_preserves_both_results() {
    let dir = workspace();
    let root = dir.path().canonicalize().unwrap();
    std::fs::write(root.join("B.java"), "class B {").unwrap();
    let check = || {
        Command::new(crate::vlie_bin())
            .arg("check")
            .arg(&root)
            .args(["--format", "json"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let session = |concurrent: bool| {
        let mut server = Server::start();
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
}
