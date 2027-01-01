// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_ipc::jsonrpc::*;

fn frames(decoder: &mut FrameDecoder, bytes: &[u8]) -> Vec<Vec<u8>> {
    decoder.push(bytes);
    std::iter::from_fn(|| decoder.next_frame().unwrap())
        .map(|frame| frame.body)
        .collect()
}

fn error(bytes: &[u8]) -> FrameError {
    let mut decoder = FrameDecoder::default();
    decoder.push(bytes);
    decoder.next_frame().unwrap_err()
}

#[test]
fn framing_work_is_linear_across_chunk_boundaries() {
    let body = vec![b'x'; 4096];
    let padding = "p".repeat(512);
    let header = format!("Content-Length: {}\r\nX-Padding: {padding}", body.len());
    let mut frame = format!("{header}\r\n\r\n").into_bytes();
    frame.extend_from_slice(&body);

    for size in [1, 7, 64] {
        let mut decoder = FrameDecoder::default();
        let cut: Vec<_> = frame
            .chunks(size)
            .flat_map(|chunk| frames(&mut decoder, chunk))
            .collect();
        decoder.finish().unwrap();
        assert_eq!(cut, std::slice::from_ref(&body));
        let work = Work {
            header_candidates: header.len() + 1,
            header_parses: 1,
            compacted_bytes: 0,
        };
        assert_eq!(*decoder.work(), work, "chunk size {size}");
    }

    for (split, parsed) in [(header.len() / 2, 4), (header.len() + 5, 5)] {
        let mut decoder = FrameDecoder::default();
        let mut coalesced = frame.repeat(4);
        coalesced.extend(&frame[..split]);
        assert_eq!(frames(&mut decoder, &coalesced), vec![body.clone(); 4]);
        assert_eq!(decoder.work().header_parses, parsed);
        assert_eq!(decoder.work().compacted_bytes, split);
        assert_eq!(
            frames(&mut decoder, &frame[split..]),
            std::slice::from_ref(&body)
        );
        decoder.finish().unwrap();
        assert_eq!(decoder.work().header_parses, 5);
        assert_eq!(decoder.work().header_candidates, 5 * (header.len() + 1));
    }
}

#[test]
fn fragmented_frames_scan_and_parse_each_header_once() {
    let body = b"abcdef".repeat(128);
    let frame = encode(&body);
    let header_end = frame
        .windows(4)
        .position(|bytes| bytes == b"\r\n\r\n")
        .unwrap();
    let mut decoder = FrameDecoder::default();
    for byte in &frame[..frame.len() - 1] {
        assert!(frames(&mut decoder, &[*byte]).is_empty());
    }
    let mut last_and_partial = frame[frame.len() - 1..].to_vec();
    last_and_partial.extend_from_slice(&frame[..header_end + 5]);
    assert_eq!(
        frames(&mut decoder, &last_and_partial),
        std::slice::from_ref(&body)
    );
    assert_eq!(frames(&mut decoder, &frame[header_end + 5..]), [body]);
    assert_eq!(decoder.work().header_candidates, 2 * (header_end + 1));
    assert_eq!(decoder.work().header_parses, 2);
}

/// The declared length alone reserves nothing, and the buffer never
/// outgrows the frame it holds.
#[test]
fn a_declared_length_allocates_nothing_ahead_of_the_body() {
    let mut decoder = FrameDecoder::default();
    let header = format!("Content-Length: {MAX_BODY}\r\n\r\n");
    decoder.push(header.as_bytes());
    assert_eq!(decoder.next_frame(), Ok(None));
    decoder.push(b"{");
    assert_eq!(decoder.next_frame(), Ok(None));
    assert!(
        decoder.buffer_capacity() < 1024,
        "{}",
        decoder.buffer_capacity()
    );
    assert_eq!(decoder.finish(), Err(FrameError::Truncated));

    let mut decoder = FrameDecoder::default();
    let length = 100_000;
    let frame = encode(&vec![b'x'; length]);
    let mut cut = Vec::new();
    for chunk in frame.chunks(4096) {
        cut.extend(frames(&mut decoder, chunk));
        assert!(decoder.buffer_capacity() <= frame.len());
    }
    assert_eq!(cut, [vec![b'x'; length]]);
    assert_eq!(decoder.next_frame(), Ok(None));
    assert!(decoder.buffer_capacity() <= RETAINED);
}

#[test]
fn the_longest_header_is_found_at_every_split_of_its_delimiter() {
    let mut frame = b"Content-Length: 2\r\nX-Padding: ".to_vec();
    frame.resize(MAX_HEADER, b'x');
    frame.extend(b"\r\n\r\n{}");
    for split in MAX_HEADER - 1..=MAX_HEADER + 4 {
        let mut decoder = FrameDecoder::default();
        let mut cut = frames(&mut decoder, &frame[..split]);
        cut.extend(frames(&mut decoder, &frame[split..]));
        assert_eq!(cut, [b"{}".to_vec()]);
        assert_eq!(decoder.work().header_candidates, MAX_HEADER + 1);
        assert_eq!(decoder.work().header_parses, 1);
    }
    frame.insert(MAX_HEADER, b'x');
    assert_eq!(error(&frame), FrameError::HeaderTooLarge);

    let mut decoder = FrameDecoder::default();
    assert!(frames(&mut decoder, &vec![b'x'; MAX_HEADER + 3]).is_empty());
    decoder.push(b"x");
    assert_eq!(decoder.next_frame(), Err(FrameError::HeaderTooLarge));
}
