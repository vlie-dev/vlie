// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_ipc::jsonrpc::{FrameDecoder, FrameError, MAX_BODY};

fn error(bytes: &[u8]) -> FrameError {
    let mut decoder = FrameDecoder::default();
    decoder.push(bytes);
    decoder.next_frame().unwrap_err()
}

#[test]
fn a_broken_header_ends_the_stream() {
    for (bytes, expected) in [
        (&b"X-Other: 2\r\n\r\n{}"[..], FrameError::InvalidLength),
        (b"Content-Length: -1\r\n\r\n", FrameError::InvalidLength),
        (b"Content-Length: +2\r\n\r\n{}", FrameError::InvalidLength),
        (b"Content-Length: \r\n\r\n", FrameError::InvalidLength),
        (
            b"Content-Length: 2\r\ncontent-length: 2\r\n\r\n{}",
            FrameError::InvalidLength,
        ),
        (
            b"Content-Length: 2\r\nBadHeader\r\n\r\n{}",
            FrameError::MalformedHeader,
        ),
        (b"\xff: 1\r\n\r\n", FrameError::MalformedHeader),
        (b"\r\n\r\n", FrameError::MalformedHeader),
        (
            b"Content-Length: 18446744073709551616\r\n\r\n",
            FrameError::BodyTooLarge,
        ),
    ] {
        assert_eq!(error(bytes), expected, "{}", bytes.escape_ascii());
    }
    let past = format!("Content-Length: {}\r\n\r\n", MAX_BODY + 1);
    assert_eq!(error(past.as_bytes()), FrameError::BodyTooLarge);
}

#[test]
fn a_content_type_may_only_name_utf8() {
    for (content_type, utf8) in [
        ("application/vscode-jsonrpc", true),
        ("application/vscode-jsonrpc; charset=utf-8", true),
        ("application/vscode-jsonrpc; charset=utf8", true),
        ("application/vscode-jsonrpc;CHARSET=\"UTF-8\"", true),
        ("application/vscode-jsonrpc; charset=utf-16", false),
    ] {
        let mut decoder = FrameDecoder::default();
        decoder.push(
            format!("Content-Type: {content_type}\r\ncontent-length:2\r\n\r\n{{}}").as_bytes(),
        );
        let frame = decoder.next_frame().unwrap().unwrap();
        assert_eq!(frame.body, b"{}");
        assert_eq!(frame.utf8, utf8, "{content_type}");
    }
}

#[test]
fn a_valid_message_at_the_exact_body_limit_can_be_followed_by_another_frame() {
    use vlie_ipc::jsonrpc::{Envelope, encode};
    let body = br#"{"jsonrpc":"2.0","method":"exit"}"#;
    let mut decoder = FrameDecoder::default();
    decoder.push(format!("Content-Length: {MAX_BODY}\r\n\r\n").as_bytes());
    decoder.push(body);
    let spaces = [b' '; 64 * 1024];
    let mut remaining = MAX_BODY - body.len() - 1;
    while remaining > 0 {
        let chunk = remaining.min(spaces.len());
        decoder.push(&spaces[..chunk]);
        remaining -= chunk;
    }
    assert!(decoder.next_frame().unwrap().is_none());
    let next = br#"{"jsonrpc":"2.0","method":"initialized"}"#;
    let mut final_chunk = vec![b' '];
    final_chunk.extend(encode(next));
    decoder.push(&final_chunk);
    let maximum = decoder.next_frame().unwrap().unwrap();
    assert_eq!(maximum.body.len(), MAX_BODY);
    assert_eq!(&maximum.body[..body.len()], body);
    assert!(maximum.body[body.len()..].iter().all(|&byte| byte == b' '));
    assert!(
        matches!(Envelope::read(&maximum), Ok(Envelope::Notification { method, .. }) if method == "exit")
    );
    assert_eq!(decoder.next_frame().unwrap().unwrap().body, next);
    assert!(decoder.next_frame().unwrap().is_none());
    assert!(decoder.finish().is_ok());
}
