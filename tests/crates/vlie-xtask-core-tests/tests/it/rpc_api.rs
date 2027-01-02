// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared blocking LSP framing contracts used by editor and release tooling.

use std::io::{self, BufReader, Write};

use serde_json::json;
use vlie_xtask_core::rpc::{MAX_BODY, MAX_HEADER, read_lsp_frame, write_lsp_frame};

#[test]
fn lsp_round_trips_adjacent_utf8_frames_without_consuming_the_next() {
    let messages = [json!({"value": "🧪"}), json!({"id": 2})];
    let mut output = Vec::new();
    for message in &messages {
        write_lsp_frame(&mut output, message).unwrap();
    }
    let expected = serde_json::to_string(&messages[0]).unwrap().len();
    assert!(output.starts_with(format!("Content-Length: {expected}\r\n\r\n").as_bytes()));
    // Force the underlying buffered reads to split every header and body.
    let mut input = BufReader::with_capacity(2, output.as_slice());
    for message in messages {
        assert_eq!(read_lsp_frame(&mut input).unwrap(), Some(message));
    }
    assert_eq!(read_lsp_frame(&mut input).unwrap(), None);
}

#[test]
fn lsp_header_and_body_limits_reject_declared_oversize_before_body_read() {
    let first = "Content-Length: 2\r\n";
    for extra in [0, 1] {
        let padding = "x".repeat(MAX_HEADER - first.len() - 3 + extra);
        let mut frame = format!("{first}X: {padding}\r\n\r\n{{}}").into_bytes();
        let mut stream = frame.as_slice();
        let result = read_lsp_frame(&mut stream);
        if extra == 0 {
            assert_eq!(result.unwrap(), Some(json!({})));
        } else {
            assert!(result.unwrap_err().to_string().contains("header exceeds"));
        }
        frame.clear();
    }
    let overlong = vec![b'x'; MAX_HEADER + 10];
    assert!(
        read_lsp_frame(&mut overlong.as_slice())
            .unwrap_err()
            .to_string()
            .contains("header exceeds")
    );
    for size in [MAX_BODY + 1, usize::MAX] {
        let wire = format!("Content-Length: {size}\r\n\r\nNEXT");
        let mut stream = wire.as_bytes();
        assert!(read_lsp_frame(&mut stream).is_err());
        assert_eq!(stream, b"\r\nNEXT");
    }
}

#[test]
fn lsp_rejects_malformed_duplicate_truncated_and_non_decimal_headers() {
    for input in [
        "Content-Length: +2\r\n\r\n{}",
        "Content-Length: -2\r\n\r\n{}",
        "Content-Length: \r\n\r\n{}",
        "Content-Length: 0\r\n\r\n",
        "Content-Length: 999999999999999999999999999999999999\r\n\r\n{}",
        "Content-Length: 2\r\ncontent-length: 2\r\n\r\n{}",
        "Content-Length: 2\n\n{}",
        "Content-Length: 2\r\n",
        "Content-Length: 3\r\n\r\n{}",
        "Content-Length: 2\r\n\r\nxx",
        "X-Other: value\r\n\r\n{}",
        "not-a-header\r\n\r\n{}",
    ] {
        assert!(read_lsp_frame(&mut input.as_bytes()).is_err(), "{input:?}");
    }
    assert!(read_lsp_frame(&mut b"\xff: value\r\n\r\n{}".as_slice()).is_err());
}

#[test]
fn lsp_optional_content_type_accepts_only_utf8_or_the_legacy_spelling() {
    for content_type in [
        "application/json",
        "application/json; charset=utf-8",
        "application/json; Charset=\"UTF8\"",
    ] {
        let message = format!("content-length:\t2 \r\nContent-Type: {content_type}\r\n\r\n{{}}");
        assert_eq!(
            read_lsp_frame(&mut message.as_bytes()).unwrap(),
            Some(json!({}))
        );
    }
    let invalid = "Content-Length: 2\r\nContent-Type: application/json; charset=latin-1\r\n\r\n{}";
    assert!(
        read_lsp_frame(&mut invalid.as_bytes())
            .unwrap_err()
            .to_string()
            .contains("unsupported LSP charset")
    );
}

#[test]
fn lsp_write_propagates_write_and_flush_errors() {
    struct Failing {
        flush: bool,
    }
    impl Write for Failing {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            if self.flush {
                Ok(data.len())
            } else {
                Err(io::ErrorKind::BrokenPipe.into())
            }
        }
        fn flush(&mut self) -> io::Result<()> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
    }
    for flush in [false, true] {
        assert!(write_lsp_frame(&mut Failing { flush }, &json!({})).is_err());
    }
}
