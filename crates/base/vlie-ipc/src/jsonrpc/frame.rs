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

/// The blank line that ends a header block.
const DELIMITER: [u8; 4] = *b"\r\n\r\n";

/// The longest header block with its delimiter.
const MAX_BLOCK: usize = MAX_HEADER + DELIMITER.len();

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
}

/// What the unread bytes start with.
#[derive(Copy, Clone, Debug)]
enum State {
    /// A header block whose end hasn't been found.
    Header(HeaderScanner),
    /// The body of a header that has been read and dropped.
    Body { length: usize, utf8: bool },
    /// Framing cannot recover after this error.
    Failed(FrameError),
}

impl Default for State {
    fn default() -> Self {
        Self::Header(HeaderScanner::default())
    }
}

/// The search for the end of one header block. It is given every byte of the block once, in
/// order, so the work stays linear however the stream is split.
#[derive(Copy, Clone, Debug, Default)]
pub struct HeaderScanner {
    /// How many bytes it was given.
    scanned: usize,
    /// How many of the last ones begin the delimiter.
    matched: usize,
}

impl HeaderScanner {
    /// Number of bytes consumed so far in this header, including any
    /// delimiter prefix. A buffered caller resumes at this position.
    pub fn position(&self) -> usize {
        self.scanned
    }

    /// Consume new header bytes until the delimiter or the size limit.
    /// Returns its end position, or `None` when more input is needed.
    /// The iterator is left at the first unread byte, including when a
    /// completed header is polled again.
    ///
    /// # Errors
    /// Returns [`FrameError::HeaderTooLarge`] if the delimiter cannot fit.
    pub fn advance(
        &mut self,
        bytes: impl IntoIterator<Item = u8>,
    ) -> Result<Option<usize>, FrameError> {
        if self.matched == DELIMITER.len() {
            return Ok(Some(self.scanned));
        }
        if self.scanned == MAX_BLOCK {
            return Err(FrameError::HeaderTooLarge);
        }
        for byte in bytes {
            self.scanned += 1;
            self.matched = if byte == DELIMITER[self.matched] {
                self.matched + 1
            } else {
                // The only byte of the delimiter that can begin it again.
                usize::from(byte == DELIMITER[0])
            };
            if self.matched == DELIMITER.len() {
                return Ok(Some(self.scanned));
            }
            if self.scanned == MAX_BLOCK {
                return Err(FrameError::HeaderTooLarge);
            }
        }
        Ok(None)
    }
}

impl FrameDecoder {
    /// Buffers the next bytes of the stream.
    pub fn push(&mut self, bytes: &[u8]) {
        if matches!(self.state, State::Failed(_)) {
            return;
        }
        let needed = self.buffer.len() + bytes.len();
        if needed > self.buffer.capacity() {
            // Double as `Vec` does, but not past the end of the frame that is being read.
            let doubled = self.buffer.capacity().saturating_mul(2);
            let goal = match self.state {
                State::Body { length, .. } if needed <= self.consumed + length => {
                    doubled.min(self.consumed + length)
                }
                State::Body { .. } | State::Header(_) | State::Failed(_) => doubled,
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
        let (length, utf8) = match self.state {
            State::Failed(error) => return Err(error),
            State::Body { length, utf8 } => (length, utf8),
            State::Header(mut scan) => {
                let unread = &self.buffer[self.consumed..];
                let end = match scan.advance(unread[scan.position()..].iter().copied()) {
                    Ok(Some(end)) => end,
                    Ok(None) => {
                        self.state = State::Header(scan);
                        self.compact();
                        return Ok(None);
                    }
                    Err(error) => {
                        self.state = State::Failed(error);
                        return Err(error);
                    }
                };
                let header = match Header::parse(&unread[..end - DELIMITER.len()]) {
                    Ok(header) => header,
                    Err(error) => {
                        self.state = State::Failed(error);
                        return Err(error);
                    }
                };
                self.consumed += end;
                (header.length, header.utf8)
            }
        };
        let Some(body) = self.buffer[self.consumed..].get(..length) else {
            self.state = State::Body { length, utf8 };
            self.compact();
            return Ok(None);
        };
        let body = body.to_vec();
        self.consumed += length;
        self.state = State::default();
        Ok(Some(Frame { body, utf8 }))
    }

    /// How many bytes wait for the rest of their frame or to be taken. A header counts until
    /// [`next_frame`](Self::next_frame) has read it.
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
        if self.buffered() == 0 && matches!(self.state, State::Header(_)) {
            Ok(())
        } else {
            Err(FrameError::Truncated)
        }
    }

    /// Moves the unread rest to the front, once for everything taken before it.
    fn compact(&mut self) {
        if self.consumed == 0 {
            return;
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
