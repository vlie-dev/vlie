// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::{BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use vlie_bench_harness::lsp_client::{Client, WaitError};
use vlie_bench_harness::lsp_client::test_support::{connected, frame, read_frame};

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

/// The bytes of a server that breaks the framing end the wait with that
/// reason, while the server still holds its output open.
fn wait_after(bytes: &'static [u8]) -> String {
    let (mut client, mut server) = connected();
    server.write_all(bytes).unwrap();
    let error = client
        .wait_notification(Duration::from_millis(500), |_| true)
        .unwrap_err();
    drop(server);
    error.to_string()
}

const BROKEN_FRAMING: &str = "the server broke the message framing";

/// The fake server stamps the instant it writes each response's first
/// byte, in the same process clock as the client, so the client's
/// first-byte stamp must sit right after it, however slow the server's
/// injected delay was.
#[test]
fn the_first_byte_stamp_follows_the_servers_write_within_a_millisecond() {
    let (mut client, server) = connected();
    let (stamps, written): (Sender<Instant>, _) = channel();
    let server_thread = std::thread::spawn(move || {
        let mut reader = BufReader::new(server.try_clone().unwrap());
        let mut writer = server;
        for _ in 0..21 {
            let request = read_frame(&mut reader).unwrap();
            std::thread::sleep(Duration::from_millis(20));
            let bytes = frame(&json!({"jsonrpc": "2.0", "id": request["id"], "result": []}));
            stamps.send(Instant::now()).unwrap();
            writer.write_all(&bytes).unwrap();
        }
    });
    let mut gaps = Vec::new();
    for _ in 0..21 {
        let response = client
            .request(
                "textDocument/foldingRange",
                json!({}),
                Duration::from_secs(5),
            )
            .unwrap();
        let server_wrote = written.recv().unwrap();
        gaps.push(response.first.saturating_duration_since(server_wrote));
        assert!(response.latency() >= Duration::from_millis(20));
    }
    gaps.sort();
    assert!(
        gaps[10] < Duration::from_millis(1),
        "p50 gap {:?}",
        gaps[10]
    );
    server_thread.join().unwrap();
}

/// The client stamps the first read before the server starts its delay.
#[test]
fn a_slow_large_answer_stamps_its_first_and_last_byte_apart() {
    struct SignalBeforeReading {
        stream: TcpStream,
        signal: Option<Sender<Instant>>,
    }

    impl Read for SignalBeforeReading {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if let Some(signal) = self.signal.take() {
                signal.send(Instant::now()).unwrap();
            }
            self.stream.read(buf)
        }
    }

    let delay = Duration::from_millis(50);
    let timeout = Duration::from_secs(5);
    let (client_end, server) = connected_streams();
    let (signal, first_read) = channel();
    // The chain enters its second reader after the client stamps the first byte.
    let reader = client_end
        .try_clone()
        .unwrap()
        .take(1)
        .chain(SignalBeforeReading {
            stream: client_end.try_clone().unwrap(),
            signal: Some(signal),
        });
    let mut client = Client::over(reader, client_end, Box::new(|_| Value::Null));
    let (stamps, written) = channel();
    let server_thread = std::thread::spawn(move || {
        let mut reader = BufReader::new(server.try_clone().unwrap());
        let mut writer = server;
        let request = read_frame(&mut reader).unwrap();
        let items: Vec<Value> = (0..20_000)
            .map(|i| json!({"name": format!("s{i}")}))
            .collect();
        let bytes = frame(&json!({"jsonrpc": "2.0", "id": request["id"], "result": items}));
        let half = bytes.len() / 2;
        let first = Instant::now();
        writer.write_all(&bytes[..half]).unwrap();
        let after_first_read = first_read.recv_timeout(timeout).unwrap();
        std::thread::sleep(delay);
        let second = Instant::now();
        writer.write_all(&bytes[half..]).unwrap();
        stamps.send((first, after_first_read, second)).unwrap();
    });
    let response = client
        .request("workspace/symbol", json!({"query": ""}), timeout)
        .unwrap();
    let (first, after_first_read, second) = written.recv().unwrap();
    assert!(
        response.first >= first,
        "first stamp {:?} preceded server write {:?}",
        response.first,
        first
    );
    assert!(
        response.first <= after_first_read,
        "first stamp {:?} was recorded after the first chunk had been framed ({:?})",
        response.first,
        after_first_read
    );
    assert!(
        response.last >= second,
        "last stamp {:?} preceded second write {:?}",
        response.last,
        second
    );
    let gap = second.saturating_duration_since(after_first_read);
    assert!(
        gap >= delay,
        "expected at least {delay:?} between parts, measured {gap:?}"
    );
    assert!(
        response.to_last_byte() >= response.latency() + gap,
        "to_last_byte {:?} was not separated from latency {:?} by gap {gap:?}",
        response.to_last_byte(),
        response.latency()
    );
    server_thread.join().unwrap();
}

/// Two requests in flight are answered out of order, and each wait gets
/// its own answer; a notification between them waits for a later wait.
#[test]
fn requests_in_flight_are_matched_by_id() {
    let (mut client, server) = connected();
    let server_thread = std::thread::spawn(move || {
        let mut reader = BufReader::new(server.try_clone().unwrap());
        let mut writer = server;
        let one = read_frame(&mut reader).unwrap();
        let two = read_frame(&mut reader).unwrap();
        for message in [
            json!({"jsonrpc": "2.0", "id": two["id"], "result": "two"}),
            json!({"jsonrpc": "2.0", "method": "$/progress", "params": {"token": 1}}),
            json!({"jsonrpc": "2.0", "id": one["id"], "error": {"code": -32801, "message": "modified"}}),
        ] {
            writer.write_all(&frame(&message)).unwrap();
        }
    });
    let one = client.send_request("a", json!({})).unwrap();
    let two = client.send_request("b", json!({})).unwrap();
    let first = client.wait_response(one, Duration::from_secs(5)).unwrap();
    assert_eq!(first.result.unwrap_err()["code"], -32801);
    let second = client.wait_response(two, Duration::from_secs(5)).unwrap();
    assert_eq!(second.result.unwrap(), "two");
    let progress = client
        .wait_notification(Duration::from_secs(5), |m| m["method"] == "$/progress")
        .unwrap();
    assert_eq!(progress.value["params"]["token"], 1);
    server_thread.join().unwrap();
}

/// The server's own request is answered by the responder, and a server
/// that closes its output ends the wait as exited.
#[test]
fn a_server_request_is_answered_and_a_closed_server_reports_exited() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let client_end = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (server, _) = listener.accept().unwrap();
    let mut client = Client::over(
        client_end.try_clone().unwrap(),
        client_end,
        Box::new(|request| json!([request["params"]["items"].as_array().map_or(0, Vec::len)])),
    );
    let server_thread = std::thread::spawn(move || {
        let mut reader = BufReader::new(server.try_clone().unwrap());
        let mut writer = server;
        let ask = json!({"jsonrpc": "2.0", "id": 7, "method": "workspace/configuration",
            "params": {"items": [{}, {}]}});
        writer.write_all(&frame(&ask)).unwrap();
        read_frame(&mut reader).unwrap()
    });
    let error = client
        .wait_notification(Duration::from_secs(5), |m| m["method"] == "never")
        .unwrap_err();
    assert_eq!(error.downcast_ref::<WaitError>(), Some(&WaitError::Exited));
    let reply = server_thread.join().unwrap();
    assert_eq!(reply["id"], 7);
    assert_eq!(reply["result"], json!([2]));
}

#[test]
fn a_header_block_without_a_usable_length_ends_the_wait() {
    for bytes in [
        &b"Content-Type: application/json\r\n\r\n{}"[..],
        b"Content-Length: two\r\n\r\n{}",
        b"Content-Length: -2\r\n\r\n{}",
    ] {
        assert_eq!(wait_after(bytes), BROKEN_FRAMING);
    }
}

#[test]
fn two_lengths_that_disagree_end_the_wait() {
    let bytes = b"Content-Length: 2\r\nContent-Length: 40\r\n\r\n{}";
    assert_eq!(wait_after(bytes), BROKEN_FRAMING);
}

#[test]
fn a_length_no_message_has_ends_the_wait() {
    let bytes = b"Content-Length: 18446744073709551615\r\n\r\n{}";
    assert_eq!(wait_after(bytes), BROKEN_FRAMING);
}

#[test]
fn output_that_never_ends_a_header_block_ends_the_wait() {
    static NOISE: [u8; 64 * 1024] = [b'x'; 64 * 1024];
    assert_eq!(wait_after(&NOISE), BROKEN_FRAMING);
}

#[test]
fn a_message_to_a_closed_server_reports_exited() {
    struct Closed;

    impl Write for Closed {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    let (_open, output) = connected_streams();
    let mut client = Client::over(output, Closed, Box::new(|_| Value::Null));
    let error = client.notify("initialized", json!({})).unwrap_err();
    assert_eq!(error.downcast_ref::<WaitError>(), Some(&WaitError::Exited));
}

#[test]
fn a_change_sends_the_next_version_of_an_open_document() {
    let (mut client, server) = connected();
    let server_thread = std::thread::spawn(move || {
        let mut reader = BufReader::new(server);
        let open = read_frame(&mut reader).unwrap();
        let change = read_frame(&mut reader).unwrap();
        (open, change)
    });
    client.open("file:///a.java", "java", "class A {}").unwrap();
    client
        .change("file:///a.java", json!([{"text": "class B {}"}]))
        .unwrap();
    assert!(client.change("file:///b.java", json!([])).is_err());
    let (open, change) = server_thread.join().unwrap();
    assert_eq!(open["params"]["textDocument"]["version"], 1);
    assert_eq!(change["params"]["textDocument"]["version"], 2);
}

/// The reader is back for the next bytes before it parses the answer it
/// has, so the time to parse a large answer isn't in the first byte of
/// the message behind it (REQ-3930).
#[test]
fn a_large_answer_is_not_parsed_before_the_next_read() {
    struct Chunks {
        chunks: std::vec::IntoIter<Vec<u8>>,
        calls: Sender<Instant>,
    }

    impl Read for Chunks {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let _ = self.calls.send(Instant::now());
            let Some(chunk) = self.chunks.next() else {
                return Ok(0);
            };
            buf[..chunk.len()].copy_from_slice(&chunk);
            Ok(chunk.len())
        }
    }

    let numbers: Vec<u32> = (0..1_000_000).collect();
    let bytes = frame(&json!({"id": 1, "result": numbers}));
    let started = Instant::now();
    let parsed: Value =
        serde_json::from_slice(&bytes[bytes.iter().position(|b| *b == b'{').unwrap()..])
            .unwrap();
    let parsing = started.elapsed();
    assert_eq!(parsed["id"], 1);
    let chunks: Vec<Vec<u8>> = bytes.chunks(32 * 1024).map(<[u8]>::to_vec).collect();
    let (calls, called) = channel();
    let reader = Chunks {
        chunks: chunks.into_iter(),
        calls,
    };
    let mut client = Client::over(reader, std::io::sink(), Box::new(|_| Value::Null));
    let id = client.send_request("test", json!({})).unwrap();
    assert_eq!(id, 1);
    client.wait_response(id, Duration::from_secs(60)).unwrap();
    // The last call finds the end of the output; the one before it
    // returned the last bytes of the answer.
    let calls: Vec<Instant> = called.iter().collect();
    let gap = calls[calls.len() - 1] - calls[calls.len() - 2];
    assert!(
        gap < parsing / 2,
        "the reader was away for {gap:?}; parsing the answer takes {parsing:?}"
    );
}
