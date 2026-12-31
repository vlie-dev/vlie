// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The server's output as framed messages, each stamped by the read that
//! delivered its first byte and the read that delivered its last.

use std::io::Read;
use std::sync::mpsc::{Receiver, channel};
use std::time::Instant;

use super::{Message, WaitError};

/// The longest header block taken for one. A server sends one or two short
/// headers, so more bytes than this without the block's end aren't framing.
const MAX_HEADER: usize = 16 * 1024;

/// The longest body taken for one: a length above it is a broken header, not
/// an answer to wait for.
const MAX_BODY: usize = 1 << 30;

/// Read `reader` until it ends, on a thread that only splits it into frames,
/// and parse each frame on a second one, so the time to parse a message
/// isn't in the stamp of the message behind it. The receiver gets each
/// message, then the reason the messages ended when it isn't the end of the
/// output.
pub(super) fn messages(reader: impl Read + Send + 'static) -> Receiver<Result<Message, WaitError>> {
    let (framed, frames) = channel();
    std::thread::spawn(move || read_frames(reader, |frame| framed.send(frame).is_ok()));
    let (parsed, incoming) = channel();
    std::thread::spawn(move || {
        for frame in frames {
            let message = match frame {
                Ok(frame) => match serde_json::from_slice(&frame.body) {
                    Ok(value) => Ok(Message {
                        value,
                        first: frame.first,
                        last: frame.last,
                    }),
                    // A body that isn't JSON is a server defect a benchmark
                    // can't time; it's dropped, and the wait for its answer
                    // times out.
                    Err(_) => continue,
                },
                Err(error) => Err(error),
            };
            if parsed.send(message).is_err() {
                return;
            }
        }
    });
    incoming
}

/// Hand each frame of `reader` to `deliver` until the output ends, its
/// framing breaks or `deliver` returns false.
fn read_frames(
    mut reader: impl Read,
    mut deliver: impl FnMut(Result<Frame, WaitError>) -> bool,
) {
    let mut framer = Framer::default();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let read = match reader.read(&mut buffer) {
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Ok(0) | Err(_) => return,
            Ok(read) => read,
        };
        let at = Instant::now();
        let mut frames = Vec::new();
        let framing = framer.feed(&buffer[..read], at, &mut frames);
        for frame in frames {
            if !deliver(Ok(frame)) {
                return;
            }
        }
        if let Err(error) = framing {
            deliver(Err(error));
            return;
        }
    }
}

/// One message's bytes and the instants its first and last one arrived.
#[derive(Debug)]
struct Frame {
    body: Vec<u8>,
    first: Instant,
    last: Instant,
}

/// Splits a byte stream into LSP frames, remembering the instant of the read
/// that delivered each frame's first byte.
#[derive(Default)]
struct Framer {
    buffer: Vec<u8>,
    first: Option<Instant>,
}

impl Framer {
    /// Add one read's bytes, stamped `at`, and append every frame they
    /// complete to `frames`. A header that doesn't say where its body ends
    /// is an error: nothing after it can be told apart.
    fn feed(
        &mut self,
        chunk: &[u8],
        at: Instant,
        frames: &mut Vec<Frame>,
    ) -> Result<(), WaitError> {
        if chunk.is_empty() {
            return Ok(());
        }
        let first = *self.first.get_or_insert(at);
        self.buffer.extend_from_slice(chunk);
        let mut first = first;
        let mut start = 0;
        while let Some((header, length)) = frame_header(&self.buffer[start..])? {
            let body = start + header;
            let Some(bytes) = self.buffer.get(body..body + length) else {
                break;
            };
            frames.push(Frame {
                body: bytes.to_vec(),
                first,
                last: at,
            });
            start = body + length;
            // What is left arrived in this read, so the next frame's first
            // byte arrived now.
            first = at;
        }
        self.buffer.drain(..start);
        self.first = (!self.buffer.is_empty()).then_some(first);
        Ok(())
    }
}

/// The end of a complete header block at the start of `buffer` and the body
/// length it declares, or `None` before the block is complete.
fn frame_header(buffer: &[u8]) -> Result<Option<(usize, usize)>, WaitError> {
    let head = &buffer[..buffer.len().min(MAX_HEADER)];
    let Some(end) = head.windows(4).position(|w| w == b"\r\n\r\n") else {
        return if head.len() < MAX_HEADER {
            Ok(None)
        } else {
            Err(WaitError::Malformed)
        };
    };
    let end = end + 4;
    let headers = std::str::from_utf8(&head[..end]).map_err(|_| WaitError::Malformed)?;
    let mut length = None;
    for line in headers.lines() {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        if !name.trim().eq_ignore_ascii_case("content-length") {
            continue;
        }
        let declared = value.trim().parse::<usize>().ok();
        let declared = declared.filter(|length| *length <= MAX_BODY);
        let declared = declared.ok_or(WaitError::Malformed)?;
        if length.is_some_and(|length| length != declared) {
            return Err(WaitError::Malformed);
        }
        length = Some(declared);
    }
    let length = length.ok_or(WaitError::Malformed)?;
    Ok(Some((end, length)))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serde_json::json;

    use super::*;
    use crate::lsp_client::tests::frame;

    fn fed(framer: &mut Framer, chunk: &[u8], at: Instant) -> Vec<Frame> {
        let mut frames = Vec::new();
        framer.feed(chunk, at, &mut frames).unwrap();
        frames
    }

    #[test]
    fn a_frame_split_across_reads_takes_its_first_and_last_read_instants() {
        let mut framer = Framer::default();
        let bytes = frame(&json!({"id": 1, "result": "x"}));
        let start = Instant::now();
        let later = start + Duration::from_millis(30);
        assert!(fed(&mut framer, &bytes[..5], start).is_empty());
        let frames = fed(&mut framer, &bytes[5..], later);
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].first, start);
        assert_eq!(frames[0].last, later);
    }

    #[test]
    fn two_frames_in_one_read_both_take_that_reads_instant() {
        let mut framer = Framer::default();
        let mut bytes = frame(&json!({"id": 1}));
        bytes.extend(frame(&json!({"id": 2})));
        let at = Instant::now();
        let frames = fed(&mut framer, &bytes, at);
        assert_eq!(frames.len(), 2);
        assert!(frames.iter().all(|f| f.first == at && f.last == at));
    }

    /// However the stream is cut, it holds the same bodies, and a frame that
    /// starts in the read that ends another takes that read's instant.
    #[test]
    fn every_cut_of_a_stream_yields_the_same_frames() {
        let bodies = [json!({"id": 1}), json!({"id": 2, "result": "\u{e9}"})];
        let first = frame(&bodies[0]);
        let bytes = [first.clone(), frame(&bodies[1])].concat();
        let start = Instant::now();
        let later = start + Duration::from_millis(30);
        for cut in 1..bytes.len() {
            let mut framer = Framer::default();
            let mut frames = fed(&mut framer, &bytes[..cut], start);
            frames.extend(fed(&mut framer, &bytes[cut..], later));
            let read: Vec<serde_json::Value> = frames
                .iter()
                .map(|f| serde_json::from_slice(&f.body).unwrap())
                .collect();
            assert_eq!(read, bodies, "cut at {cut}");
            let second = if cut <= first.len() { later } else { start };
            assert_eq!(frames[1].first, second, "cut at {cut}");
        }
    }

    #[test]
    fn a_header_name_matches_in_any_case() {
        assert_eq!(
            frame_header(b"content-length: 2\r\n\r\n{}"),
            Ok(Some((21, 2)))
        );
        assert_eq!(frame_header(b"Content-Length: 2\r\n"), Ok(None));
    }

    /// The frames before a broken header still answer their requests.
    #[test]
    fn the_frames_before_a_broken_header_are_delivered() {
        let mut bytes = frame(&json!({"id": 1}));
        bytes.extend(b"Content-Length: x\r\n\r\n{}");
        let mut frames = Vec::new();
        let framing = Framer::default().feed(&bytes, Instant::now(), &mut frames);
        assert_eq!(framing, Err(WaitError::Malformed));
        assert_eq!(frames.len(), 1);
    }
}
