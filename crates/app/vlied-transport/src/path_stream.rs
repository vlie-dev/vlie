// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Translate complete LSP messages at the daemon session boundary. IPC chunks can split either
//! a header or a JSON body, and workspace edits can put file URIs in object keys.

use std::io;
use std::sync::Arc;

use serde_json::Value;
use vlie_ipc::jsonrpc::{
    Envelope, Frame, FrameDecoder, FrameError, INTERNAL_ERROR, MAX_BODY, Rejection, encode,
};
use vlie_lsp_protocol::logging::DAEMON_TARGET;
use vlie_sync_dispatch::path_map::SessionPaths;

mod translate;

use self::translate::translate_message;

/// The longest record of a CLI's output, as long as the longest LSP message.
const MAX_RECORD: usize = MAX_BODY;

/// Which side of the session supplies a message.
#[derive(Copy, Clone)]
pub enum Direction {
    /// From the client to the daemon.
    Incoming,
    /// From the daemon to the client.
    Outgoing,
}

/// What becomes of one message.
#[derive(Debug, PartialEq, Eq)]
pub enum Translated {
    /// The framed message for the other side.
    Forward(Vec<u8>),
    /// The framed error response for the side that sent an invalid message.
    Answer(Vec<u8>),
}

/// An LSP stream whose messages pass the session boundary one by one. It may be split anywhere,
/// including in the middle of a URI's UTF-8 bytes.
pub struct LspStream {
    paths: Arc<SessionPaths>,
    direction: Direction,
    frames: FrameDecoder,
}

impl LspStream {
    /// Frames messages in the given direction under the authorized paths.
    pub fn new(paths: Arc<SessionPaths>, direction: Direction) -> Self {
        Self {
            paths,
            direction,
            frames: FrameDecoder::default(),
        }
    }

    /// Consume the next incoming chunk and return complete translated frames.
    ///
    /// # Errors
    /// Returns an error for broken framing or an unauthorized path.
    pub fn push(&mut self, bytes: &[u8]) -> io::Result<Vec<Translated>> {
        self.frames.push(bytes);
        let mut messages = Vec::new();
        while let Some(frame) = self.frames.next_frame().map_err(broken)? {
            messages.extend(self.translate(&frame)?);
        }
        Ok(messages)
    }

    /// Finish an LSP stream at EOF.
    ///
    /// # Errors
    /// Returns an error when the last LSP frame is incomplete.
    pub fn finish(&self) -> io::Result<()> {
        self.frames.finish().map_err(broken)
    }

    /// What the two sides get of a message. An error is one that ends the session, such as a path
    /// outside it.
    fn translate(&self, frame: &Frame) -> io::Result<Vec<Translated>> {
        let envelope = match Envelope::read(frame) {
            Ok(envelope) => envelope,
            Err(rejection) => return Ok(self.refuse(&rejection)),
        };
        let mut message: Value = match serde_json::from_slice(&frame.body) {
            Ok(message) => message,
            Err(error) if matches!(envelope, Envelope::Report { .. }) => {
                // No report is answered, so that two peers don't report each other's.
                tracing::warn!(target: DAEMON_TARGET, %error, "dropped an unreadable error report");
                return Ok(Vec::new());
            }
            Err(error) => return Ok(self.refuse(&envelope.reject(error.to_string()))),
        };
        translate_message(&mut message, &self.paths, self.direction)?;
        let body = serde_json::to_vec(&message).map_err(io::Error::other)?;
        Ok(vec![Translated::Forward(encode(&body))])
    }

    /// The client hears of its invalid message, and the server's is reported in the log. Whoever
    /// waits for the response that an invalid one was meant to be gets an error in its place.
    fn refuse(&self, rejection: &Rejection) -> Vec<Translated> {
        let (answer, code) = match self.direction {
            Direction::Incoming => {
                let answer = Translated::Answer(encode(&rejection.answer()));
                (Some(answer), rejection.code)
            }
            Direction::Outgoing => {
                tracing::error!(
                    target: DAEMON_TARGET,
                    error = %rejection,
                    "the language server sent an invalid message"
                );
                (None, INTERNAL_ERROR)
            }
        };
        let failure = rejection
            .failure(code)
            .map(|body| Translated::Forward(encode(&body)));
        answer.into_iter().chain(failure).collect()
    }
}

fn broken(error: FrameError) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

/// A CLI stream containing path-bearing text and structured JSON records.
/// The framing cursor advances over new bytes only, including across chunks
/// that end inside a pretty-printed document or a UTF-8 character.
pub struct DisplayStream {
    paths: Arc<SessionPaths>,
    pending: Vec<u8>,
    scanned: usize,
    frame: DisplayFrame,
}

#[derive(Copy, Clone, Default)]
enum DisplayFrame {
    #[default]
    Start,
    Line,
    Json {
        depth: usize,
        quoted: bool,
        escaped: bool,
        first_line: bool,
    },
}

impl DisplayFrame {
    /// Whether this byte ends a complete record. JSON syntax and path
    /// translation are handled by the existing JSON decoder after framing.
    fn advance(&mut self, byte: u8, record: &[u8]) -> bool {
        match self {
            Self::Start => match byte {
                b'\n' => return true,
                b' ' | b'\t' | b'\r' => {}
                b'{' | b'[' | b'"' => {
                    *self = Self::Json {
                        depth: usize::from(byte != b'"'),
                        quoted: byte == b'"',
                        escaped: false,
                        first_line: true,
                    };
                }
                _ => *self = Self::Line,
            },
            Self::Line => return byte == b'\n',
            Self::Json {
                depth,
                quoted,
                escaped,
                first_line,
            } => {
                if *quoted {
                    // A raw newline cannot belong to a JSON string.
                    if byte == b'\n' {
                        return true;
                    }
                    if *escaped {
                        *escaped = false;
                    } else if byte == b'\\' {
                        *escaped = true;
                    } else if byte == b'"' {
                        *quoted = false;
                        if *depth == 0 {
                            *self = Self::Line;
                        }
                    }
                } else {
                    match byte {
                        b'{' | b'[' => *depth += 1,
                        b'}' | b']' => {
                            // Unquoted JSON always has an open container.
                            *depth -= 1;
                            if *depth == 0 {
                                *self = Self::Line;
                            }
                        }
                        b'"' => *quoted = true,
                        b'\n' if *first_line => {
                            *first_line = false;
                            // Ordinary text may begin with a brace or bracket.
                            // Probe that first line once so malformed text can
                            // be delivered immediately; a valid incomplete
                            // prefix is scanned incrementally from here on.
                            if serde_json::from_slice::<Value>(record)
                                .is_err_and(|error| !error.is_eof())
                            {
                                return true;
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        false
    }
}

impl DisplayStream {
    /// Frames CLI output records under the authorized paths.
    pub fn new(paths: Arc<SessionPaths>) -> Self {
        Self {
            paths,
            pending: Vec::new(),
            scanned: 0,
            frame: DisplayFrame::default(),
        }
    }

    /// Consume the next output chunk and return complete display records.
    /// On error, the stream state is left unchanged so no partial frame or
    /// invalid bytes remain buffered.
    ///
    /// # Errors
    /// Returns an error for invalid UTF-8 or an oversized display record.
    pub fn push(&mut self, bytes: &[u8]) -> io::Result<Vec<Vec<u8>>> {
        let prev_len = self.pending.len();
        self.pending.extend_from_slice(bytes);
        let mut frame = self.frame;
        let mut consumed = 0;
        for index in self.scanned..self.pending.len() {
            let record = &self.pending[consumed..=index];
            if record.len() > MAX_RECORD {
                self.pending.truncate(prev_len);
                return Err(invalid("CLI output record is too large"));
            }
            if frame.advance(self.pending[index], record) {
                consumed = index + 1;
                frame = DisplayFrame::default();
            }
        }
        if consumed == 0 {
            self.frame = frame;
            self.scanned = self.pending.len();
            return Ok(Vec::new());
        }
        let text = match std::str::from_utf8(&self.pending[..consumed]) {
            Ok(text) => text,
            Err(error) => {
                self.pending.truncate(prev_len);
                return Err(io::Error::other(error));
            }
        };
        let translated = vlied_output::output::path_translation::translate(text, self.paths.map());
        self.pending.drain(..consumed);
        self.frame = frame;
        self.scanned = self.pending.len();
        Ok(vec![translated.into_bytes()])
    }

    /// The scan cursor and pending bytes used by framing work-count tests.
    #[cfg(feature = "test-utils")]
    pub fn scan_progress(&self) -> (usize, usize) {
        (self.scanned, self.pending.len())
    }

    /// Translate the final record at EOF, which need not end in a newline.
    ///
    /// # Errors
    /// Returns an error for invalid UTF-8.
    pub fn finish(self) -> io::Result<Vec<u8>> {
        let text = std::str::from_utf8(&self.pending).map_err(io::Error::other)?;
        Ok(vlied_output::output::path_translation::translate(text, self.paths.map()).into_bytes())
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
