// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A scripted MCP client over `vlie mcp`.

use std::io::{BufRead as _, BufReader, Read, Write as _};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};

use serde_json::{Value, json};

use crate::lsp::{SESSION_BOUND, wait_within};

/// A started `vlie mcp` that is asked one thing at a time.
pub struct McpClient {
    child: Child,
    stdin: Option<ChildStdin>,
    messages: Receiver<Result<Value, String>>,
    last_id: u64,
}

impl McpClient {
    /// Starts `vlie mcp` on `root`, where `vlie` is the binary in its
    /// environment.
    ///
    /// # Panics
    ///
    /// Panics when the process can't be started.
    #[must_use]
    pub fn start(mut vlie: Command, root: &Path) -> Self {
        vlie.args(["mcp", "--root"]).arg(root);
        Self::launch(vlie)
    }

    /// Starts a command containing the configured MCP server arguments.
    ///
    /// # Panics
    /// Panics when the process cannot be started.
    #[must_use]
    pub fn launch(vlie: Command) -> Self {
        Self::launch_with_stderr(vlie, Stdio::null())
    }

    /// Starts a command with its separate print and diagnostic output routed
    /// to the supplied stderr sink.
    ///
    /// # Panics
    ///
    /// Panics when the process cannot be started.
    #[must_use]
    pub fn launch_with_stderr(mut vlie: Command, stderr: Stdio) -> Self {
        let mut child = vlie
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(stderr)
            .spawn()
            .expect("vlie mcp starts");
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().expect("stdout is piped");
        let messages = spawn_reader(stdout);
        Self {
            child,
            stdin,
            messages,
            last_id: 0,
        }
    }

    /// Sends the request `method`, or a notification when `id` is `None`.
    ///
    /// # Panics
    ///
    /// Panics when the server's input is closed.
    pub fn send(&mut self, id: Option<u64>, method: &str, mut params: Value) {
        params["_meta"]["io.modelcontextprotocol/protocolVersion"] = json!("2026-07-28");
        params["_meta"]["io.modelcontextprotocol/clientCapabilities"] = json!({});
        let mut message = json!({"jsonrpc":"2.0","method":method,"params":params});
        if let Some(id) = id {
            message["id"] = json!(id);
        }
        let stdin = self.stdin.as_mut().expect("the input is open");
        writeln!(stdin, "{message}").expect("the server reads its input");
    }

    /// The next message the server writes.
    ///
    /// # Panics
    ///
    /// Panics when none arrives within a minute or when the server writes a
    /// malformed or unreadable line.
    #[must_use]
    pub fn receive(&self) -> Value {
        self.messages
            .recv_timeout(SESSION_BOUND)
            .expect("the server answers")
            .unwrap_or_else(|error| panic!("the server wrote a malformed message: {error}"))
    }

    /// Calls `vlie_eval` with `arguments` and returns the call's result.
    ///
    /// # Panics
    ///
    /// Panics when the server doesn't answer this call with a result.
    #[must_use]
    pub fn eval(&mut self, arguments: &Value) -> Value {
        self.last_id += 1;
        let id = self.last_id;
        self.send(
            Some(id),
            "tools/call",
            json!({"name":"vlie_eval","arguments":arguments}),
        );
        let mut reply = self.receive();
        assert_eq!(reply["id"], id, "{reply}");
        assert!(reply["result"].is_object(), "{reply}");
        reply["result"].take()
    }

    /// Closes the input and waits for the server to end successfully.
    ///
    /// # Panics
    ///
    /// Panics when it doesn't.
    pub fn finish(mut self) {
        drop(self.stdin.take());
        let status = wait_within(&mut self.child, SESSION_BOUND, "vlie mcp still runs");
        assert!(status.success(), "{status}");
    }
}

impl Drop for McpClient {
    fn drop(&mut self) {
        // Neither fails in a way a test can use: the process may be gone.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn spawn_reader(stdout: impl Read + Send + 'static) -> Receiver<Result<Value, String>> {
    let (sender, messages) = channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let item = match line {
                Ok(line) => serde_json::from_str(&line)
                    .map_err(|error| format!("a line that isn't JSON ({line:?}): {error}")),
                Err(error) => Err(format!("unreadable line: {error}")),
            };
            let is_err = item.is_err();
            if sender.send(item).is_err() || is_err {
                break;
            }
        }
    });
    messages
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::*;

    struct FailingReader;

    impl Read for FailingReader {
        fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("simulated stdout read failure"))
        }
    }

    #[test]
    fn reader_surfaces_read_errors_and_non_json_lines() {
        let non_json = spawn_reader(io::Cursor::new(b"not-json\n".to_vec()));
        let err = non_json
            .recv_timeout(SESSION_BOUND)
            .expect("error arrives")
            .expect_err("non-JSON must be reported as an error");
        assert!(err.contains("a line that isn't JSON"), "{err}");

        let failed = spawn_reader(FailingReader);
        let err = failed
            .recv_timeout(SESSION_BOUND)
            .expect("read error arrives")
            .expect_err("read failure must be reported as an error");
        assert!(err.contains("unreadable line"), "{err}");
        assert!(err.contains("simulated stdout read failure"), "{err}");
    }

    #[cfg(unix)]
    #[test]
    fn receive_panics_with_reason_on_non_json_and_unreadable_stdout() {
        let mut non_json_cmd = Command::new("sh");
        non_json_cmd.args(["-c", "printf 'not-json\\n'"]);
        let client = McpClient::launch(non_json_cmd);
        let panic = std::panic::catch_unwind(|| client.receive())
            .expect_err("non-JSON stdout must panic in receive");
        let msg = panic
            .downcast_ref::<String>()
            .map(String::as_str)
            .unwrap_or_default();
        assert!(msg.contains("a line that isn't JSON"), "{msg}");

        let mut invalid_utf8_cmd = Command::new("sh");
        invalid_utf8_cmd.args(["-c", "printf '\\377\\n'"]);
        let client = McpClient::launch(invalid_utf8_cmd);
        let panic = std::panic::catch_unwind(|| client.receive())
            .expect_err("invalid UTF-8 stdout must panic in receive");
        let msg = panic
            .downcast_ref::<String>()
            .map(String::as_str)
            .unwrap_or_default();
        assert!(msg.contains("unreadable line"), "{msg}");
    }
}
