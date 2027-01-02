// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A scripted MCP client over `vlie mcp`.

use std::io::{BufRead as _, BufReader, Read, Write as _};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};

use serde_json::{Value, json};

use crate::lsp::{SESSION_BOUND, reap_after_eof, wait_within};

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
        drop(self.stdin.take());
        reap_after_eof(&mut self.child);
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
