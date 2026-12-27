// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A scripted MCP client over `vlie mcp`.

use std::io::{BufRead as _, BufReader, Write as _};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};

use serde_json::{Value, json};

use crate::lsp::{SESSION_BOUND, wait_within};

/// A started `vlie mcp` that is asked one thing at a time.
pub struct McpClient {
    child: Child,
    stdin: Option<ChildStdin>,
    messages: Receiver<Value>,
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
    pub fn launch(mut vlie: Command) -> Self {
        let mut child = vlie
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("vlie mcp starts");
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().expect("stdout is piped");
        let (sender, messages) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                let message = serde_json::from_str(&line).expect("one JSON message per line");
                if sender.send(message).is_err() {
                    break;
                }
            }
        });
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
        params["_meta"] = json!({
            "io.modelcontextprotocol/protocolVersion":"2026-07-28",
            "io.modelcontextprotocol/clientCapabilities":{},
        });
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
    /// Panics when none arrives within a minute.
    #[must_use]
    pub fn receive(&self) -> Value {
        self.messages
            .recv_timeout(SESSION_BOUND)
            .expect("the server answers")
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
