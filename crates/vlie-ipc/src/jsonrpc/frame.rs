// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `Content-Length` frames, cut from a stream that may be split anywhere.

/// The longest header block, without the blank line that ends it. It holds a length and perhaps a
/// content type, so a longer one is no header.
pub const MAX_HEADER: usize = 8 * 1024;

/// The longest message body, large enough for the text of any document an editor opens.
pub const MAX_BODY: usize = 64 * 1024 * 1024;

/// The capacity an idle decoder keeps, so one large message doesn't hold its memory for good.
const RETAINED: usize = 64 * 1024;

const DELIMITER: &[u8] = b"\r\n\r\n";

/// Why a stream can't be cut into messages any further. The next message can't be found after one
/// of these, so the stream ends.
#[derive(Copy, Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FrameError {
    /// The header block doesn't end within [`MAX_HEADER`].
    #[error("the message header is longer than {MAX_HEADER} bytes")]
    HeaderTooLarge,
    /// A header line isn't a field.
    #[error("the message header is malformed")]
    MalformedHeader,
    /// No `Content-Length`, more than one, or one that isn't a decimal number.
    #[error("the message header has no single valid Content-Length")]
    InvalidLength,
    /// The declared length exceeds [`MAX_BODY`].
    #[error("the declared message length exceeds {MAX_BODY} bytes")]
    BodyTooLarge,
    /// The stream ended inside a message.
    #[error("the stream ended inside a message")]
    Truncated,
}

/// One message as it was framed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    /// The bytes the header announced.
    pub body: Vec<u8>,
    /// Whether the header leaves the body in UTF-8, the only encoding of the protocol.
    pub utf8: bool,
}

/// Cuts a byte stream into [`Frame`]s.
///
/// It checks a header against the limits before it buffers the body, and its buffer grows with the
/// bytes that arrive, never ahead of them to a declared length.
#[derive(Debug, Default)]
pub struct FrameDecoder {
    buffer: Vec<u8>,
    /// Where the unread part of `buffer` starts.
    consumed: usize,
    state: State,
    #[cfg(test)]
    work: Work,
}

/// How far the unread frame is known. Offsets are relative to its start.
#[derive(Copy, Clone, Debug)]
enum State {
    Header {
        scanned: usize,
    },
    Body {
        start: usize,
        end: usize,
        utf8: bool,
    },
}

impl Default for State {
    fn default() -> Self {
        Self::Header { scanned: 0 }
    }
}

/// What the decoder did, which must stay linear in its input.
#[cfg(test)]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Work {
    header_candidates: usize,
    header_parses: usize,
    compacted_bytes: usize,
}

impl FrameDecoder {
    /// Buffers the next bytes of the stream.
    pub fn push(&mut self, bytes: &[u8]) {
        let needed = self.buffer.len() + bytes.len();
        if needed > self.buffer.capacity() {
            // Double as `Vec` does, but not past the end of the frame that is being read.
            let doubled = self.buffer.capacity().saturating_mul(2);
            let goal = match self.state {
                State::Body { end, .. } => doubled.min(self.consumed + end),
                State::Header { .. } => doubled,
            };
            self.buffer
                .reserve_exact(goal.max(needed) - self.buffer.len());
        }
        self.buffer.extend_from_slice(bytes);
    }

    /// The next complete frame, or `None` until more bytes arrive.
    ///
    /// # Errors
    ///
    /// Returns an error when the stream breaks the framing or exceeds a limit.
    pub fn next_frame(&mut self) -> Result<Option<Frame>, FrameError> {
        let unread = &self.buffer[self.consumed..];
        let (start, end, utf8) = match self.state {
            State::Body { start, end, utf8 } => (start, end, utf8),
            State::Header { scanned } => {
                let found = unread[scanned..]
                    .windows(DELIMITER.len())
                    .position(|candidate| {
                        #[cfg(test)]
                        {
                            self.work.header_candidates += 1;
                        }
                        candidate == DELIMITER
                    });
                let Some(length) = found.map(|offset| scanned + offset) else {
                    // The last three bytes can begin the delimiter; every earlier candidate has
                    // been looked at.
                    let partial = DELIMITER.len() - 1;
                    if unread.len() > MAX_HEADER + partial {
                        return Err(FrameError::HeaderTooLarge);
                    }
                    self.state = State::Header {
                        scanned: unread.len().saturating_sub(partial),
                    };
                    self.compact();
                    return Ok(None);
                };
                if length > MAX_HEADER {
                    return Err(FrameError::HeaderTooLarge);
                }
                #[cfg(test)]
                {
                    self.work.header_parses += 1;
                }
                let header = Header::parse(&unread[..length])?;
                let start = length + DELIMITER.len();
                (start, start + header.length, header.utf8)
            }
        };
        self.state = State::Body { start, end, utf8 };
        let Some(body) = unread.get(start..end) else {
            self.compact();
            return Ok(None);
        };
        let body = body.to_vec();
        self.consumed += end;
        self.state = State::default();
        Ok(Some(Frame { body, utf8 }))
    }

    /// How many bytes wait for the rest of their frame or to be taken.
    #[must_use]
    pub fn buffered(&self) -> usize {
        self.buffer.len() - self.consumed
    }

    /// Checks that the stream may end here.
    ///
    /// # Errors
    ///
    /// Returns [`FrameError::Truncated`] when it ended inside a frame.
    pub fn finish(&self) -> Result<(), FrameError> {
        if self.buffered() == 0 {
            Ok(())
        } else {
            Err(FrameError::Truncated)
        }
    }

    /// Moves the unread rest to the front, once for all the frames taken before it.
    fn compact(&mut self) {
        if self.consumed == 0 {
            return;
        }
        #[cfg(test)]
        {
            self.work.compacted_bytes += self.buffer.len() - self.consumed;
        }
        self.buffer.drain(..self.consumed);
        self.consumed = 0;
        self.buffer.shrink_to(RETAINED);
    }
}

/// The fields of a header block that matter.
struct Header {
    length: usize,
    utf8: bool,
}

impl Header {
    fn parse(bytes: &[u8]) -> Result<Self, FrameError> {
        let text = std::str::from_utf8(bytes).map_err(|_| FrameError::MalformedHeader)?;
        let mut length = None;
        let mut utf8 = true;
        for line in text.split("\r\n") {
            let (name, value) = line.split_once(':').ok_or(FrameError::MalformedHeader)?;
            let value = value.trim_matches([' ', '\t']);
            if name.eq_ignore_ascii_case("Content-Length") {
                // `parse` alone would accept a sign.
                let digits = !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit());
                if length.is_some() || !digits {
                    return Err(FrameError::InvalidLength);
                }
                // A number that doesn't fit is a length all the same, and too large.
                let value = value.parse().map_err(|_| FrameError::BodyTooLarge)?;
                if value > MAX_BODY {
                    return Err(FrameError::BodyTooLarge);
                }
                length = Some(value);
            } else if name.eq_ignore_ascii_case("Content-Type") {
                utf8 = names_utf8(value);
            }
        }
        Ok(Self {
            length: length.ok_or(FrameError::InvalidLength)?,
            utf8,
        })
    }
}

/// Whether a content type leaves its text in UTF-8. The protocol accepts the misspelling `utf8`
/// for older clients, and a type without a charset means UTF-8.
fn names_utf8(content_type: &str) -> bool {
    content_type
        .split(';')
        .skip(1)
        .filter_map(|parameter| parameter.split_once('='))
        .filter(|(name, _)| name.trim().eq_ignore_ascii_case("charset"))
        .all(|(_, charset)| {
            let charset = charset.trim().trim_matches('"');
            charset.eq_ignore_ascii_case("utf-8") || charset.eq_ignore_ascii_case("utf8")
        })
}

/// Frames `body` for the stream.
#[must_use]
pub fn encode(body: &[u8]) -> Vec<u8> {
    let mut frame = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    frame.extend_from_slice(body);
    frame
}

#[cfg(test)]
mod tests {
    use super::*;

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
            assert_eq!(decoder.work, work, "chunk size {size}");
        }

        for (split, parsed) in [(header.len() / 2, 4), (header.len() + 5, 5)] {
            let mut decoder = FrameDecoder::default();
            let mut coalesced = frame.repeat(4);
            coalesced.extend(&frame[..split]);
            assert_eq!(frames(&mut decoder, &coalesced), vec![body.clone(); 4]);
            assert_eq!(decoder.work.header_parses, parsed);
            assert_eq!(decoder.work.compacted_bytes, split);
            assert_eq!(
                frames(&mut decoder, &frame[split..]),
                std::slice::from_ref(&body)
            );
            decoder.finish().unwrap();
            assert_eq!(decoder.work.header_parses, 5);
            assert_eq!(decoder.work.header_candidates, 5 * (header.len() + 1));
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
        assert_eq!(decoder.work.header_candidates, 2 * (header_end + 1));
        assert_eq!(decoder.work.header_parses, 2);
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
            decoder.buffer.capacity() < 1024,
            "{}",
            decoder.buffer.capacity()
        );
        assert_eq!(decoder.finish(), Err(FrameError::Truncated));

        let mut decoder = FrameDecoder::default();
        let length = 100_000;
        let frame = encode(&vec![b'x'; length]);
        let mut cut = Vec::new();
        for chunk in frame.chunks(4096) {
            cut.extend(frames(&mut decoder, chunk));
            assert!(decoder.buffer.capacity() <= frame.len());
        }
        assert_eq!(cut, [vec![b'x'; length]]);
        assert_eq!(decoder.next_frame(), Ok(None));
        assert!(decoder.buffer.capacity() <= RETAINED);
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
            assert_eq!(decoder.work.header_candidates, MAX_HEADER + 1);
            assert_eq!(decoder.work.header_parses, 1);
        }
        frame.insert(MAX_HEADER, b'x');
        assert_eq!(error(&frame), FrameError::HeaderTooLarge);

        let mut decoder = FrameDecoder::default();
        assert!(frames(&mut decoder, &vec![b'x'; MAX_HEADER + 3]).is_empty());
        decoder.push(b"x");
        assert_eq!(decoder.next_frame(), Err(FrameError::HeaderTooLarge));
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
}
