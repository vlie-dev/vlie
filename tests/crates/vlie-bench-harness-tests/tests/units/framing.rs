// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::Read;
use std::time::{Duration, Instant};

use serde_json::json;
use vlie_bench_harness::lsp_client::WaitError;
use vlie_bench_harness::lsp_client::framing::{Framer, frame_header, messages_with_decoder};
use vlie_bench_harness::lsp_client::outbox::Outbox;
use vlie_bench_harness_tests::lsp::frame;

use super::pipe::Input;

#[test]
fn a_header_block_declares_its_end_and_body_length() {
    for (bytes, expected) in [
        (&b"Content-Length: 0\r\n\r\n"[..], Ok(Some((21, 0)))),
        (b"Content-Length:12\r\n\r\n", Ok(Some((21, 12)))),
        (
            b"Content-Type: x\r\nContent-Length: 3\r\n\r\nabc",
            Ok(Some((38, 3))),
        ),
        (b"junk\r\nContent-Length: 1\r\n\r\n", Ok(Some((27, 1)))),
        (
            b"Content-Length: 4\r\ncontent-length: 4\r\n\r\n",
            Ok(Some((40, 4))),
        ),
        (
            b"Content-Length: 1073741824\r\n\r\n",
            Ok(Some((30, 1 << 30))),
        ),
        (
            b"Content-Length: 1073741825\r\n\r\n",
            Err(WaitError::Malformed),
        ),
        (
            b"Content-Length: 4\r\nContent-Length: 5\r\n\r\n",
            Err(WaitError::Malformed),
        ),
        (b"Content-Length: \r\n\r\n", Err(WaitError::Malformed)),
        (b"\r\n\r\n", Err(WaitError::Malformed)),
        (
            b"X: \xff\r\nContent-Length: 1\r\n\r\n",
            Err(WaitError::Malformed),
        ),
        (b"Content-Length: 1\r\n\r", Ok(None)),
        (b"", Ok(None)),
    ] {
        assert_eq!(
            frame_header(bytes),
            expected,
            "input: {:?}",
            String::from_utf8_lossy(bytes)
        );
    }
}

#[test]
fn a_header_block_may_be_sixteen_kibibytes_and_no_longer() {
    let block = |length: usize| {
        let mut bytes = b"Content-Length: 1\r\nX: ".to_vec();
        bytes.resize(length - 4, b'a');
        bytes.extend(b"\r\n\r\n");
        bytes
    };
    assert_eq!(frame_header(&block(16_384)), Ok(Some((16_384, 1))));
    assert_eq!(frame_header(&block(16_385)), Err(WaitError::Malformed));
    assert_eq!(frame_header(&[b'a'; 16_383]), Ok(None));
    assert_eq!(frame_header(&[b'a'; 16_384]), Err(WaitError::Malformed));
}

#[test]
fn an_empty_read_starts_no_frame() {
    let mut framer = Framer::default();
    let mut frames = Vec::new();
    let early = Instant::now();
    let late = early + Duration::from_millis(5);
    framer.feed(b"", early, &mut frames).unwrap();
    framer.feed(&frame(&json!(1)), late, &mut frames).unwrap();
    assert_eq!(frames.len(), 1);
    assert_eq!((frames[0].first, frames[0].last), (late, late));
}

/// A frame that begins in the read after another ended takes that read's
/// instant, not the earlier frame's.
#[test]
fn a_frame_after_a_finished_one_starts_its_own_clock() {
    let mut framer = Framer::default();
    let mut frames = Vec::new();
    let early = Instant::now();
    let late = early + Duration::from_millis(5);
    framer.feed(&frame(&json!(1)), early, &mut frames).unwrap();
    framer.feed(&frame(&json!(2)), late, &mut frames).unwrap();
    assert_eq!(frames[1].first, late);
}

/// A read that fails once with `Interrupted` is read again; another failure
/// ends the output.
#[test]
fn an_interrupted_read_is_retried_and_another_error_ends_the_output() {
    struct Flaky(Vec<std::io::Result<Vec<u8>>>);
    impl Read for Flaky {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.0.is_empty() {
                return Ok(0);
            }
            let chunk = self.0.remove(0)?;
            buf[..chunk.len()].copy_from_slice(&chunk);
            Ok(chunk.len())
        }
    }
    let reader = Flaky(vec![
        Err(std::io::ErrorKind::Interrupted.into()),
        Ok(frame(&json!(1))),
        Err(std::io::ErrorKind::ConnectionReset.into()),
        Ok(frame(&json!(2))),
    ]);
    let messages = messages_with_decoder(
        reader,
        std::sync::Arc::new(vlie_bench_harness::lsp_client::SystemEventClock),
        |bytes| serde_json::from_slice(bytes),
    );
    let values: Vec<_> = messages.iter().map(|m| m.unwrap().value).collect();
    assert_eq!(values, [json!(1)]);
}

#[test]
fn a_body_that_is_not_json_is_dropped_and_broken_framing_comes_last() {
    let mut bytes = b"Content-Length: 1\r\n\r\n{".to_vec();
    bytes.extend(frame(&json!(2)));
    bytes.extend(b"Content-Length: x\r\n\r\n");
    let messages = messages_with_decoder(
        std::io::Cursor::new(bytes),
        std::sync::Arc::new(vlie_bench_harness::lsp_client::SystemEventClock),
        |body| serde_json::from_slice(body),
    );
    let got: Vec<_> = messages
        .iter()
        .map(|message| message.map(|m| m.value))
        .collect();
    assert_eq!(got, [Ok(json!(2)), Err(WaitError::Malformed)]);
}

#[test]
fn a_frame_declares_its_length_in_bytes_not_characters() {
    let (written, input) = std::sync::mpsc::channel();
    let mut outbox = Outbox::new(
        Input(written),
        std::sync::Arc::new(vlie_bench_harness::lsp_client::SystemEventClock),
    );
    outbox.queue(&json!("\u{e9}"));
    outbox.flush(Duration::from_secs(5)).unwrap();
    assert_eq!(
        input.recv().unwrap(),
        "Content-Length: 4\r\n\r\n\"\u{e9}\"".as_bytes()
    );
}

#[test]
fn a_flush_with_nothing_queued_has_no_write_to_report() {
    let (written, _input) = std::sync::mpsc::channel();
    let mut outbox = Outbox::new(
        Input(written),
        std::sync::Arc::new(vlie_bench_harness::lsp_client::SystemEventClock),
    );
    assert_eq!(outbox.flush(Duration::ZERO), Err(WaitError::Exited));
}

#[test]
fn a_write_the_server_refuses_reports_it_exited() {
    let (written, input) = std::sync::mpsc::channel();
    drop(input);
    let mut outbox = Outbox::new(
        Input(written),
        std::sync::Arc::new(vlie_bench_harness::lsp_client::SystemEventClock),
    );
    outbox.queue(&json!(1));
    assert_eq!(outbox.flush(Duration::from_secs(5)), Err(WaitError::Exited));
}
