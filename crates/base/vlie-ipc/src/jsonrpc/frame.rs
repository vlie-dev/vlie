// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `Content-Length` frames, cut from a stream that may be split anywhere.

/// The longest header block, without the blank line that ends it. It holds a length and perhaps a
/// content type, so a longer one is no header.
pub const MAX_HEADER: usize = 8 * 1024;

/// The longest message body, large enough for the text of any document an editor opens.
pub const MAX_BODY: usize = 64 * 1024 * 1024;

/// The capacity an idle decoder keeps, so one large message doesn't hold its memory for good.
pub const RETAINED: usize = 64 * 1024;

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
    #[cfg(feature = "test-utils")]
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
#[cfg(feature = "test-utils")]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Work {
    pub header_candidates: usize,
    pub header_parses: usize,
    pub compacted_bytes: usize,
}

impl FrameDecoder {
    /// The current allocation retained by the decoder.
    pub fn buffer_capacity(&self) -> usize {
        self.buffer.capacity()
    }

    /// Work counts for instrumented framing tests.
    #[cfg(feature = "test-utils")]
    pub fn work(&self) -> &Work {
        &self.work
    }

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
                        #[cfg(feature = "test-utils")]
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
                #[cfg(feature = "test-utils")]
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
        #[cfg(feature = "test-utils")]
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
