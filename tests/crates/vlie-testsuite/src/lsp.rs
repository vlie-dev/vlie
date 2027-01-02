// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A scripted language server client over `vlie lsp`.

use std::io::{BufRead, BufReader, Read as _, Write as _};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

/// How long the server has to exit once its client is gone (REQ-9959).
const EXIT_BOUND: Duration = Duration::from_secs(5);

/// How long a short session may take from start to exit on a loaded
/// machine, the start and its `initialize` included.
pub const SESSION_BOUND: Duration = Duration::from_secs(60);

/// The `file:` URI of absolute `path`, with every byte a URI path can't
/// carry percent-escaped. A Unix path is escaped byte for byte; on Windows the
/// separator becomes `/`.
#[must_use]
pub fn file_uri(path: &std::path::Path) -> String {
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

/// A started `vlie lsp`, with the messages it writes read on a thread.
pub struct LspClient {
    child: Child,
    stdin: Option<ChildStdin>,
    messages: Receiver<Result<Value, String>>,
}

impl LspClient {
    /// Starts `vlie lsp`, where `vlie` is the binary in its environment.
    ///
    /// # Panics
    ///
    /// Panics when the process can't be started.
    #[must_use]
    pub fn start(vlie: Command) -> Self {
        Self::start_with_stderr(vlie, Stdio::null())
    }

    /// Starts `vlie lsp` with its stderr going to `stderr`.
    ///
    /// # Panics
    ///
    /// Panics when the process can't be started.
    #[must_use]
    pub fn start_with_stderr(mut vlie: Command, stderr: Stdio) -> Self {
        let mut child = vlie
            .arg("lsp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(stderr)
            .spawn()
            .expect("vlie lsp starts");
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().expect("stdout is piped");
        let (sender, messages) = channel();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                match read_message(&mut reader) {
                    Ok(Some(message)) => {
                        if sender.send(Ok(message)).is_err() {
                            break;
                        }
                    }
                    Ok(None) => break,
                    Err(error) => {
                        let _ = sender.send(Err(error));
                        break;
                    }
                }
            }
        });
        Self {
            child,
            stdin,
            messages,
        }
    }

    /// Sends one message, framed.
    ///
    /// # Panics
    ///
    /// Panics when the server's input is closed.
    pub fn send(&mut self, message: &Value) {
        let body = message.to_string();
        self.send_bytes(format!("Content-Length: {}\r\n\r\n{body}", body.len()).as_bytes());
    }

    /// Sends `bytes` as they are, for input that isn't a framed message.
    ///
    /// # Panics
    ///
    /// Panics when the server's input is closed.
    pub fn send_bytes(&mut self, bytes: &[u8]) {
        let stdin = self.stdin.as_mut().expect("the input is open");
        stdin
            .write_all(bytes)
            .and_then(|()| stdin.flush())
            .expect("the server reads its input");
    }

    /// Initialize a session on `workspace`, with `process_id` as the client's
    /// process, and start its indexing.
    ///
    /// # Panics
    ///
    /// Panics when the server doesn't answer with its capabilities.
    pub fn initialize(&mut self, workspace: &Path, process_id: &Value) {
        self.initialize_with_capabilities(workspace, process_id, &json!({}));
    }

    /// [`initialize`](Self::initialize) as a client with `capabilities`.
    ///
    /// # Panics
    ///
    /// Panics when the server doesn't answer with its capabilities.
    pub fn initialize_with_capabilities(
        &mut self,
        workspace: &Path,
        process_id: &Value,
        capabilities: &Value,
    ) {
        let root = file_uri(workspace);
        self.send(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"processId": process_id, "rootUri": root, "capabilities": capabilities, "trace": "messages"}
        }));
        let response = self.receive_until(|message| message["id"] == 1);
        assert!(response["result"]["capabilities"].is_object(), "{response}");
        self.send(&json!({"jsonrpc": "2.0", "method": "initialized", "params": {}}));
    }

    /// The next message, for a wait on work that outlasts [`SESSION_BOUND`],
    /// as a real build does.
    ///
    /// # Panics
    ///
    /// Panics when none arrives within `bound`, or when it is malformed.
    #[must_use]
    pub fn receive_within(&self, bound: Duration) -> Value {
        self.messages
            .recv_timeout(bound)
            .expect("the server sends a message")
            .unwrap_or_else(|error| panic!("the server wrote a malformed frame: {error}"))
    }

    /// The first message `matches` accepts, those before it dropped.
    ///
    /// # Panics
    ///
    /// Panics when none arrives within [`SESSION_BOUND`].
    pub fn receive_until(&self, mut matches: impl FnMut(&Value) -> bool) -> Value {
        let deadline = Instant::now() + SESSION_BOUND;
        loop {
            let message = self
                .messages
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .expect("the server sends the awaited message")
                .unwrap_or_else(|error| panic!("the server wrote a malformed frame: {error}"));
            if matches(&message) {
                return message;
            }
        }
    }

    /// Closes the server's input, as a client that goes away does.
    pub fn close_input(&mut self) {
        drop(self.stdin.take());
    }

    /// Whether the process has ended.
    ///
    /// # Panics
    ///
    /// Panics when the process can't be asked.
    pub fn has_exited(&mut self) -> bool {
        self.child
            .try_wait()
            .expect("the child can be polled")
            .is_some()
    }

    /// Waits up to `bound` for the process to end.
    ///
    /// # Panics
    ///
    /// Panics with `still` when it runs past the bound.
    pub fn exit_within(&mut self, bound: Duration, still: &str) -> std::process::ExitStatus {
        wait_within(&mut self.child, bound, still)
    }

    /// The exit code, once the process exits within five seconds.
    ///
    /// # Panics
    ///
    /// Panics when it runs longer or a signal ends it.
    pub fn exit_code(&mut self) -> i32 {
        self.exit_within(
            EXIT_BOUND,
            "the server still runs after its client went away,",
        )
        .code()
        .expect("the server exits, not killed")
    }
}

impl Drop for LspClient {
    fn drop(&mut self) {
        self.close_input();
        reap_after_eof(&mut self.child);
    }
}

/// The next framed message `reader` holds, or `None` where its input ends
/// between frames. A frame is `Content-Length:` and `Content-Type:` header
/// lines, a blank line and the JSON body the length counts; any other byte
/// is an error, so reading to the end accounts for every byte of the input.
///
/// # Errors
///
/// Says which part of a frame is malformed.
pub fn read_message(reader: &mut impl BufRead) -> Result<Option<Value>, String> {
    read_message_body(reader)?
        .map(|body| {
            serde_json::from_slice(&body).map_err(|e| format!("a body that isn't JSON: {e}"))
        })
        .transpose()
}

/// [`read_message`] that leaves the body as the bytes of the frame.
///
/// # Errors
///
/// Says which part of a frame is malformed.
pub fn read_message_body(reader: &mut impl BufRead) -> Result<Option<Vec<u8>>, String> {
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
            if length.is_some() {
                return Err("duplicate Content-Length header".to_owned());
            }
            let value = value
                .parse::<usize>()
                .map_err(|e| format!("a bad length {value:?}: {e}"))?;
            length = Some(value);
        } else if !header.starts_with("Content-Type: ") {
            return Err(format!("not a frame header: {line:?}"));
        }
    }
    let length = length.ok_or("a frame without Content-Length")?;
    let mut body = Vec::new();
    std::io::Read::take(reader, length as u64)
        .read_to_end(&mut body)
        .map_err(|e| format!("unreadable body of length {length}: {e}"))?;
    if body.len() != length {
        return Err(format!(
            "a body shorter than its length {length}: got {} bytes",
            body.len()
        ));
    }
    Ok(Some(body))
}

/// Wait up to `bound` for `child` to exit, killing it and failing with
/// `still` when it runs past the bound.
///
/// # Panics
///
/// Panics when the process runs past the bound, or can't be asked.
pub fn wait_within(child: &mut Child, bound: Duration, still: &str) -> std::process::ExitStatus {
    if let Some(status) = poll_exit(child, bound).expect("the child can be polled") {
        return status;
    }
    let _ = child.kill();
    let _ = child.wait();
    panic!("{still} {bound:?} on");
}

/// Allow a server whose stdin was closed to exit and flush its profiles.
/// Fall back to killing it only if it cannot be reaped within the hang guard.
pub(crate) fn reap_after_eof(child: &mut Child) {
    if !matches!(poll_exit(child, SESSION_BOUND), Ok(Some(_))) {
        let _ = child.kill();
        let _ = child.wait();
    }
}

fn poll_exit(
    child: &mut Child,
    bound: Duration,
) -> std::io::Result<Option<std::process::ExitStatus>> {
    let deadline = Instant::now() + bound;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        if Instant::now() > deadline {
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}
