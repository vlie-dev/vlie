// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! An in-memory server behind the client's streams: each message the client
//! writes is recorded and answered before the write returns.

use parking_lot::Mutex;
use std::io::Write;
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};

use serde_json::{Value, json};
use vlie_bench_harness::lsp_client::Client;
use vlie_bench_harness_tests::lsp::{ChannelReader, frame, read_frame};

/// In what a script returns, closes the server's output.
pub const HANG_UP: Value = Value::Null;

/// Every message the client wrote, in order.
#[derive(Clone, Default)]
pub struct Log(Arc<Mutex<Vec<Value>>>);

impl Log {
    pub fn messages(&self) -> Vec<Value> {
        self.0.lock().clone()
    }

    /// Each message's method, without its `textDocument/` prefix.
    pub fn methods(&self) -> Vec<String> {
        self.messages()
            .iter()
            .filter_map(|message| message["method"].as_str())
            .map(|method| method.trim_start_matches("textDocument/").to_string())
            .collect()
    }

    /// The params of every message of `method`.
    pub fn params(&self, method: &str) -> Vec<Value> {
        self.messages()
            .iter()
            .filter(|message| message["method"] == method)
            .map(|message| message["params"].clone())
            .collect()
    }
}

struct Input<F> {
    script: F,
    output: Option<Sender<Vec<u8>>>,
    log: Log,
}

impl<F: FnMut(&Value) -> Vec<Value>> Write for Input<F> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let mut rest = bytes;
        while let Some(message) = read_frame(&mut rest) {
            self.log.0.lock().push(message.clone());
            for reply in (self.script)(&message) {
                if reply == HANG_UP {
                    self.output = None;
                } else if let Some(output) = &self.output {
                    let _ = output.send(frame(&reply));
                }
            }
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A client of a server that sends what `script` returns for each message.
pub fn client(script: impl FnMut(&Value) -> Vec<Value> + Send + 'static) -> (Client, Log) {
    let (output, chunks) = channel();
    let log = Log::default();
    let input = Input {
        script,
        output: Some(output),
        log: log.clone(),
    };
    let reader = ChannelReader::new(chunks);
    let client = Client::over(reader, input, Box::new(|_| Value::Null));
    (client, log)
}

/// The response to `request` with this result or error.
pub fn response(request: &Value, answer: Result<Value, Value>) -> Value {
    let mut reply = json!({"jsonrpc": "2.0", "id": request["id"]});
    match answer {
        Ok(result) => reply["result"] = result,
        Err(error) => reply["error"] = error,
    }
    reply
}

/// A client of a server that answers each request with what `answer` says and
/// takes notifications silently.
pub fn answering(
    mut answer: impl FnMut(&Value) -> Result<Value, Value> + Send + 'static,
) -> (Client, Log) {
    client(move |message| {
        if message.get("id").is_none() {
            return Vec::new();
        }
        vec![response(message, answer(message))]
    })
}
