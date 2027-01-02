// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_ipc::jsonrpc::{
    Frame, FrameDecoder, FrameError, HeaderScanner, MAX_BODY, MAX_HEADER, encode,
};

use super::wire_fixture::Random;

/// Takes every frame that is complete, and the error that ends the stream.
fn drain(decoder: &mut FrameDecoder, frames: &mut Vec<Frame>) -> Result<(), FrameError> {
    while let Some(frame) = decoder.next_frame()? {
        frames.push(frame);
    }
    Ok(())
}

/// What a decoder makes of `bytes` that arrive in `chunks`, and whether the stream may end there.
fn decode<'a>(chunks: impl IntoIterator<Item = &'a [u8]>) -> (Vec<Frame>, Result<(), FrameError>) {
    let mut decoder = FrameDecoder::default();
    let mut frames = Vec::new();
    for chunk in chunks {
        decoder.push(chunk);
        if let Err(error) = drain(&mut decoder, &mut frames) {
            return (frames, Err(error));
        }
    }
    let end = decoder.finish();
    (frames, end)
}

fn error(bytes: &[u8]) -> FrameError {
    let mut decoder = FrameDecoder::default();
    decoder.push(bytes);
    decoder.next_frame().unwrap_err()
}

fn utf8(body: &[u8]) -> Frame {
    Frame {
        body: body.to_vec(),
        utf8: true,
    }
}

#[test]
fn a_broken_header_ends_the_stream() {
    for (bytes, expected) in [
        (&b"X-Other: 2\r\n\r\n{}"[..], FrameError::InvalidLength),
        (b"Content-Length: -1\r\n\r\n", FrameError::InvalidLength),
        (b"Content-Length: +2\r\n\r\n{}", FrameError::InvalidLength),
        (b"Content-Length: 2.0\r\n\r\n{}", FrameError::InvalidLength),
        (b"Content-Length: 0x2\r\n\r\n{}", FrameError::InvalidLength),
        (b"Content-Length: 1 1\r\n\r\n{}", FrameError::InvalidLength),
        (b"Content-Length: \r\n\r\n", FrameError::InvalidLength),
        (b"Content-Length : 2\r\n\r\n{}", FrameError::InvalidLength),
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
            b"\r\nContent-Length: 2\r\n\r\n{}",
            FrameError::MalformedHeader,
        ),
        (
            b"Content-Length: 18446744073709551616\r\n\r\n",
            FrameError::BodyTooLarge,
        ),
    ] {
        assert_eq!(error(bytes), expected, "{}", bytes.escape_ascii());
        // The next message can't be found, so the error stays and no later byte mends it.
        let mut decoder = FrameDecoder::default();
        decoder.push(bytes);
        assert_eq!(decoder.next_frame(), Err(expected));
        let retained = decoder.buffered();
        decoder.push(&encode(b"{}"));
        assert_eq!(decoder.buffered(), retained);
        assert_eq!(decoder.next_frame(), Err(expected));
    }
}

#[test]
fn a_header_is_read_by_field_name_in_any_case_and_order() {
    for header in [
        "Content-Length: 2",
        "content-LENGTH:2",
        "Content-Length:\t 2 \t",
        "Content-Length: 0002",
        "X-Empty:\r\nContent-Length: 2",
        "Content-Length: 2\r\nX-Other: a: b",
        // A name that only begins or ends like the length is another field.
        "X-Content-Length: 9\r\nContent-Length: 2\r\nContent-Lengths: 9",
    ] {
        let stream = format!("{header}\r\n\r\n{{}}");
        assert_eq!(
            decode([stream.as_bytes()]),
            (vec![utf8(b"{}")], Ok(())),
            "{header:?}"
        );
    }
}

#[test]
fn a_body_may_be_as_long_as_the_limit_and_no_longer() {
    let header = |length: usize| format!("Content-Length: {length}\r\n\r\n");
    let mut decoder = FrameDecoder::default();
    decoder.push(header(MAX_BODY).as_bytes());
    assert_eq!(decoder.next_frame(), Ok(None));
    assert_eq!(
        error(header(MAX_BODY + 1).as_bytes()),
        FrameError::BodyTooLarge
    );
    assert_eq!(MAX_BODY, 64 * 1024 * 1024);
}

#[test]
fn a_content_type_may_only_name_utf8() {
    for (content_type, utf8) in [
        ("application/vscode-jsonrpc", true),
        ("application/vscode-jsonrpc; charset=utf-8", true),
        ("application/vscode-jsonrpc; charset=utf8", true),
        ("application/vscode-jsonrpc;CHARSET=\"UTF-8\"", true),
        ("application/vscode-jsonrpc; charset = utf-8 ; q=1", true),
        ("application/vscode-jsonrpc; charset=utf-16", false),
        ("application/vscode-jsonrpc; charset=utf-8x", false),
        ("application/vscode-jsonrpc; charset=", false),
        ("application/vscode-jsonrpc; q=1; charset=latin1", false),
        // One of two charsets is still another charset.
        ("a/b; charset=utf-8; charset=latin1", false),
        ("a/b; charset=latin1; charset=utf-8", false),
        // Neither another parameter nor a word alone names a charset.
        ("a/b; boundary=utf-16", true),
        ("a/b; charset", true),
        ("charset=utf-16", true),
        ("", true),
    ] {
        let stream = format!("Content-Type: {content_type}\r\ncontent-length:2\r\n\r\n{{}}");
        let frame = Frame {
            body: b"{}".to_vec(),
            utf8,
        };
        assert_eq!(
            decode([stream.as_bytes()]),
            (vec![frame], Ok(())),
            "{content_type}"
        );
    }
}

#[test]
fn a_content_type_says_nothing_about_the_next_message() {
    let mut stream = b"Content-Type: a/b; charset=utf-16\r\nContent-Length: 1\r\n\r\na".to_vec();
    stream.extend(encode(b"b"));
    let other = Frame {
        body: b"a".to_vec(),
        utf8: false,
    };
    assert_eq!(decode([&stream[..]]), (vec![other, utf8(b"b")], Ok(())));
}

#[test]
fn an_encoded_body_has_its_length_in_bytes_and_decodes_to_itself() {
    for (body, framed) in [
        ("", "Content-Length: 0\r\n\r\n"),
        ("{}", "Content-Length: 2\r\n\r\n{}"),
        ("é", "Content-Length: 2\r\n\r\né"),
        ("\r\n\r\n", "Content-Length: 4\r\n\r\n\r\n\r\n"),
    ] {
        assert_eq!(encode(body.as_bytes()), framed.as_bytes());
        assert_eq!(
            decode([framed.as_bytes()]),
            (vec![utf8(body.as_bytes())], Ok(()))
        );
    }
}

/// A scan that skipped a byte, or looked at one twice, would place the end of a header wrongly at
/// some split. The headers hold what nearly is the delimiter.
#[test]
fn messages_are_cut_alike_wherever_the_stream_is_split() {
    let mut stream = Vec::new();
    for (header, body) in [
        ("X-A: \r\r\nContent-Length: 4\r\nX-B: \r", "\r\n\r\n"),
        ("Content-Length: 0", ""),
        ("X-C:\r\n\rX-D: \n\r\nContent-Length: 3", "{1}"),
        (
            "Content-Length: 26\r\nX-E: \n\n",
            "Content-Length: 9\r\n\r\nabcde",
        ),
    ] {
        stream.extend(format!("{header}\r\n\r\n{body}").into_bytes());
    }
    let expected = [
        &b"\r\n\r\n"[..],
        b"",
        b"{1}",
        b"Content-Length: 9\r\n\r\nabcde",
    ]
    .map(utf8);

    assert_eq!(decode([&stream[..]]), (expected.to_vec(), Ok(())));
    assert_eq!(decode(stream.chunks(1)), (expected.to_vec(), Ok(())));
    for split in 0..=stream.len() {
        let (start, end) = stream.split_at(split);
        assert_eq!(
            decode([start, end]),
            (expected.to_vec(), Ok(())),
            "split at {split}"
        );
    }
}

/// Observe consumption at the input boundary of the actual header scanner.
/// Every fragmented byte is visited once, even at a partial delimiter and
/// when a complete header is polled repeatedly.
#[test]
fn fragmented_headers_consume_each_byte_once_and_leave_the_body() {
    let mut header = b"Content-Length: 4\r\nX-Padding: ".to_vec();
    header.resize(MAX_HEADER, b'x');
    header.extend(b"\r\n\r\n");
    let body = b"\r\n\r\n";
    for width in [1, 2, 3, 5, header.len()] {
        let mut scanner = HeaderScanner::default();
        let mut seen = 0;
        for chunk in header.chunks(width) {
            let before = seen;
            let end = scanner
                .advance(chunk.iter().copied().inspect(|_| seen += 1))
                .unwrap();
            assert_eq!(seen - before, chunk.len());
            assert_eq!(scanner.position(), seen);
            assert_eq!(end, (seen == header.len()).then_some(header.len()));
            if end.is_none() {
                assert_eq!(scanner.advance(std::iter::empty()), Ok(None));
            }
        }
        assert_eq!(seen, header.len());
        assert_eq!(
            scanner.advance(body.iter().copied().inspect(|_| seen += 1)),
            Ok(Some(header.len()))
        );
        assert_eq!(seen, header.len(), "body must remain unread");
    }

    let mut scanner = HeaderScanner::default();
    let mut stream = header.iter().chain(body).copied();
    assert_eq!(scanner.advance(&mut stream), Ok(Some(header.len())));
    assert_eq!(stream.collect::<Vec<_>>(), body);

    let mut decoder = FrameDecoder::default();
    decoder.push(&header);
    assert_eq!(decoder.next_frame(), Ok(None));
    // The parsed header is no longer buffered, so waiting for fragments can
    // only read the body and cannot parse that header again.
    assert_eq!(decoder.buffered(), 0);
    for &byte in &body[..3] {
        decoder.push(&[byte]);
        assert_eq!(decoder.next_frame(), Ok(None));
        assert_eq!(decoder.next_frame(), Ok(None));
    }
    decoder.push(&body[3..]);
    assert_eq!(decoder.next_frame(), Ok(Some(utf8(body))));
    assert_eq!(decoder.finish(), Ok(()));
}

#[test]
fn an_overlong_header_stops_consuming_input_at_its_limit() {
    let mut scanner = HeaderScanner::default();
    let mut seen = 0;
    let bytes = std::iter::repeat_n(b'x', MAX_HEADER + 100);
    assert_eq!(
        scanner.advance(bytes.inspect(|_| seen += 1)),
        Err(FrameError::HeaderTooLarge)
    );
    assert_eq!(seen, MAX_HEADER + 4);
    assert_eq!(
        scanner.advance(b"\r\n\r\n".iter().copied().inspect(|_| seen += 1)),
        Err(FrameError::HeaderTooLarge)
    );
    assert_eq!(seen, MAX_HEADER + 4);
}

#[test]
fn any_messages_split_anywhere_come_back_in_order() {
    for seed in 0..300 {
        let mut random = Random(seed);
        let mut stream = Vec::new();
        let mut expected = Vec::new();
        for _ in 0..random.below(8) {
            let mut body = random.bytes(80);
            if random.below(3) == 0 {
                body.extend(b"\r\n\r\nContent-Length: 1\r\n\r\n");
            }
            let length = format!("Content-Length: {}", body.len());
            let padding = format!("X-P: {}", "\r".repeat(random.below(4)));
            let fields = match random.below(3) {
                0 => vec![length],
                1 => vec![padding, length],
                _ => vec![length, padding],
            };
            stream.extend(fields.join("\r\n").into_bytes());
            stream.extend(b"\r\n\r\n");
            stream.extend(&body);
            expected.push(utf8(&body));
        }
        let mut rest = &stream[..];
        let mut chunks = Vec::new();
        while !rest.is_empty() {
            let (chunk, tail) = rest.split_at(rest.len().min(random.below(60)));
            chunks.push(chunk);
            rest = tail;
        }
        assert_eq!(decode(chunks), (expected, Ok(())), "seed {seed}");
    }
}

/// Input of any kind gives the same messages and the same end, whole or in pieces.
#[test]
fn a_stream_of_any_bytes_ends_alike_whole_and_in_pieces() {
    let pieces = [
        "\r",
        "\n",
        "\r\n",
        "\r\n\r\n",
        ":",
        " ",
        "1",
        "3",
        "+",
        "abc",
        "Content-Length: 3",
        "Content-Length",
        "Content-Type: a; charset=utf-16",
        "Content-Length: 3\r\n\r\nabc",
    ];
    let mut ends = [0; 2];
    for seed in 0..3000 {
        let mut random = Random(seed);
        let stream: String = (0..random.below(14))
            .map(|_| random.pick(&pieces))
            .collect();
        let whole = decode([stream.as_bytes()]);
        ends[usize::from(whole.1.is_ok())] += 1;
        assert_eq!(whole, decode(stream.as_bytes().chunks(1)), "{stream:?}");
        let size = 1 + random.below(9);
        assert_eq!(
            whole,
            decode(stream.as_bytes().chunks(size)),
            "{stream:?} by {size}"
        );
    }
    assert!(ends.iter().all(|&count| count > 100), "{ends:?}");
}

#[test]
fn the_longest_header_is_found_at_every_split_of_its_delimiter() {
    let mut stream = b"Content-Length: 2\r\nX-Padding: ".to_vec();
    stream.resize(MAX_HEADER, b'x');
    stream.extend(b"\r\n\r\n{}");
    for split in MAX_HEADER - 1..=MAX_HEADER + 5 {
        let (start, end) = stream.split_at(split);
        assert_eq!(
            decode([start, end]),
            (vec![utf8(b"{}")], Ok(())),
            "split at {split}"
        );
    }
    assert_eq!(decode(stream.chunks(1)), (vec![utf8(b"{}")], Ok(())));

    // One byte more, whether the delimiter has arrived or not.
    stream.insert(MAX_HEADER, b'x');
    assert_eq!(error(&stream), FrameError::HeaderTooLarge);
    assert_eq!(
        decode(stream.chunks(1)),
        (Vec::new(), Err(FrameError::HeaderTooLarge))
    );
    for filler in *b"x\r" {
        let mut decoder = FrameDecoder::default();
        decoder.push(&vec![filler; MAX_HEADER + 3]);
        assert_eq!(decoder.next_frame(), Ok(None));
        decoder.push(&[filler]);
        assert_eq!(decoder.next_frame(), Err(FrameError::HeaderTooLarge));
        decoder.push(b"\r\n\r\n");
        assert_eq!(decoder.next_frame(), Err(FrameError::HeaderTooLarge));
    }
}

/// The limit is that of one header, not of the stream.
#[test]
fn the_header_limit_starts_again_with_each_message() {
    let mut message = b"Content-Length: 1\r\nX-Padding: ".to_vec();
    message.resize(MAX_HEADER, b'x');
    message.extend(b"\r\n\r\n1");
    let stream = message.repeat(3);
    let expected = vec![utf8(b"1"); 3];
    assert_eq!(decode([&stream[..]]), (expected.clone(), Ok(())));
    assert_eq!(decode(stream.chunks(4093)), (expected, Ok(())));
}

/// A header that has been read is gone, so no later chunk of a long body makes the decoder read
/// it again.
#[test]
fn a_header_is_dropped_as_soon_as_it_is_read() {
    let header = format!(
        "X-Padding: {}\r\nContent-Length: 1000\r\n\r\n",
        "p".repeat(500)
    );
    let mut decoder = FrameDecoder::default();
    decoder.push(&header.as_bytes()[..header.len() - 1]);
    assert_eq!(decoder.next_frame(), Ok(None));
    assert_eq!(decoder.buffered(), header.len() - 1);
    decoder.push(b"\n");
    assert_eq!(decoder.next_frame(), Ok(None));
    assert_eq!(decoder.buffered(), 0);
    for length in 1..1000 {
        decoder.push(b"b");
        assert_eq!(decoder.next_frame(), Ok(None));
        assert_eq!(decoder.buffered(), length);
    }
    decoder.push(b"b");
    assert_eq!(decoder.next_frame(), Ok(Some(utf8(&[b'b'; 1000]))));
    assert_eq!(decoder.buffered(), 0);
}

#[test]
fn a_stream_may_end_only_between_messages() {
    let message = b"Content-Length: 2\r\n\r\n{}";
    for end in 0..=message.len() {
        let (frames, finished) = decode([&message[..end]]);
        let whole = end == message.len();
        assert_eq!(frames.len(), usize::from(whole), "{end}");
        let expected = if end == 0 || whole {
            Ok(())
        } else {
            Err(FrameError::Truncated)
        };
        assert_eq!(finished, expected, "{end}");
    }
    // A message that nobody took is no end either.
    let mut decoder = FrameDecoder::default();
    decoder.push(message);
    assert_eq!(decoder.finish(), Err(FrameError::Truncated));
    assert_eq!(decoder.next_frame(), Ok(Some(utf8(b"{}"))));
    assert_eq!(decoder.finish(), Ok(()));
}
