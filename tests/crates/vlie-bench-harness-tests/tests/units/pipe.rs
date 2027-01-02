// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! In-memory streams standing for a server's input and output.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use serde_json::Value;
use vlie_bench_harness::lsp_client::{Client, Responder};
use vlie_bench_harness_tests::lsp::{frame, read_frame};

use vlie_test_mocks::ChannelReader;
pub use vlie_test_mocks::ChannelWriter as Input;

/// The server's side of a client.
pub struct Server {
    output: Sender<Vec<u8>>,
    input: Receiver<Vec<u8>>,
}

impl Server {
    /// Send `message` to the client.
    pub fn say(&self, message: &Value) {
        self.output.send(frame(message)).expect("the client reads");
    }

    /// The next message the client wrote.
    pub fn heard(&self) -> Value {
        let bytes = self
            .input
            .recv_timeout(Duration::from_secs(5))
            .expect("the client wrote a message");
        read_frame(&mut bytes.as_slice()).expect("the message is framed")
    }

    /// Whether the client has written nothing that wasn't heard.
    pub fn heard_nothing(&self) -> bool {
        self.input.try_recv().is_err()
    }
}

/// A client that answers server requests with `responder`, and its server.
pub fn client_with(responder: Responder) -> (Client, Server) {
    let (output, chunks) = channel();
    let (written, input) = channel();
    let reader = ChannelReader::new(chunks);
    let client = Client::over(reader, Input(written), responder);
    (client, Server { output, input })
}

/// A client that answers every server request with `null`, and its server.
pub fn client() -> (Client, Server) {
    client_with(Box::new(|_| Value::Null))
}
