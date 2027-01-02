// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public benchmark harness facts, answer judging, protocol client, process lifecycle, and
//! comparison contract tests.

#[cfg(test)]
use vlie_test_support as _;

/// LSP client and framing helpers shared by benchmark unit tests.
pub mod lsp {
    use std::io::BufRead;
    use std::net::{TcpListener, TcpStream};

    use serde_json::Value;

    use vlie_bench_harness::lsp_client::Client;

    /// Encode a fake server message with its LSP framing.
    pub fn frame(value: &Value) -> Vec<u8> {
        let body = value.to_string();
        format!("Content-Length: {}\r\n\r\n{body}", body.len()).into_bytes()
    }

    /// Reads one framed message from a fake server's input.
    pub fn read_frame(reader: &mut impl BufRead) -> Option<Value> {
        let mut length = None;
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).ok()? == 0 {
                return None;
            }
            if line == "\r\n" {
                break;
            }
            if let Some(value) = line.strip_prefix("Content-Length: ") {
                length = value.trim().parse::<usize>().ok();
            }
        }
        let mut body = vec![0; length?];
        reader.read_exact(&mut body).ok()?;
        serde_json::from_slice(&body).ok()
    }

    fn connected_streams() -> (TcpStream, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback test listener");
        let addr = listener.local_addr().expect("read loopback listener addr");
        let client_end = TcpStream::connect(addr).expect("connect to loopback test listener");
        let (server_end, _) = listener.accept().expect("accept loopback test client");
        server_end
            .set_nodelay(true)
            .expect("disable Nagle on test server socket");
        client_end
            .set_nodelay(true)
            .expect("disable Nagle on test client socket");
        (client_end, server_end)
    }

    pub use vlie_test_mocks::{ChannelReader, ChannelWriter};

    /// A client connected to an in-memory server's input and output.
    pub fn memory_connected() -> (Client, ChannelReader, ChannelWriter) {
        let (client_read, server_write) = vlie_test_mocks::channel_pipe();
        let (server_read, client_write) = vlie_test_mocks::channel_pipe();
        let client = Client::over(client_read, client_write, Box::new(|_| Value::Null));
        (client, server_read, server_write)
    }

    /// A connected client and the server end of its socket.
    pub fn connected() -> (Client, TcpStream) {
        let (client_end, server_end) = connected_streams();
        let client = Client::over(
            client_end
                .try_clone()
                .expect("clone loopback test client stream"),
            client_end,
            Box::new(|_| Value::Null),
        );
        (client, server_end)
    }
}

/// Minimal valid server description used by benchmark fixtures.
pub fn minimal_description() -> vlie_bench_harness::servers::Description {
    vlie_bench_harness::servers::Description::parse(
        "example",
        include_str!("../tests/fixtures/minimal_server.toml"),
    )
    .expect("minimal server description parses")
}
