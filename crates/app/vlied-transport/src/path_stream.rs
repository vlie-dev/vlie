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
pub(crate) enum Translated {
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

    pub(crate) fn push(&mut self, bytes: &[u8]) -> io::Result<Vec<Translated>> {
        self.frames.push(bytes);
        let mut messages = Vec::new();
        while let Some(frame) = self.frames.next_frame().map_err(broken)? {
            messages.extend(self.translate(&frame)?);
        }
        Ok(messages)
    }

    pub(crate) fn finish(&self) -> io::Result<()> {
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

#[derive(Default)]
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

    pub(crate) fn push(&mut self, bytes: &[u8]) -> io::Result<Vec<Vec<u8>>> {
        self.pending.extend_from_slice(bytes);
        let mut consumed = 0;
        for index in self.scanned..self.pending.len() {
            let record = &self.pending[consumed..=index];
            if record.len() > MAX_RECORD {
                return Err(invalid("CLI output record is too large"));
            }
            if self.frame.advance(self.pending[index], record) {
                consumed = index + 1;
                self.frame = DisplayFrame::default();
            }
        }
        self.scanned = self.pending.len() - consumed;
        if consumed == 0 {
            return Ok(Vec::new());
        }
        let text = std::str::from_utf8(&self.pending[..consumed]).map_err(io::Error::other)?;
        let translated = vlied_output::output::path_translation::translate(text, self.paths.map());
        self.pending.drain(..consumed);
        Ok(vec![translated.into_bytes()])
    }

    pub(crate) fn finish(self) -> io::Result<Vec<u8>> {
        let text = std::str::from_utf8(&self.pending).map_err(io::Error::other)?;
        Ok(vlied_output::output::path_translation::translate(text, self.paths.map()).into_bytes())
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use vlie_ipc::jsonrpc::MAX_HEADER;
    use vlie_sync_dispatch::path_map::PathMap;

    /// The framed messages for the other side, where none is refused.
    fn forwarded(messages: Vec<Translated>) -> Vec<Vec<u8>> {
        let forward = |message| match message {
            Translated::Forward(frame) => frame,
            Translated::Answer(answer) => panic!("{}", answer.escape_ascii()),
        };
        messages.into_iter().map(forward).collect()
    }

    fn unmapped_paths(root: &Path) -> Arc<SessionPaths> {
        Arc::new(
            SessionPaths::attach(
                PathMap::new(&[]).unwrap(),
                root.canonicalize().unwrap(),
                Path::new("."),
                &[],
                &[],
            )
            .unwrap(),
        )
    }

    #[test]
    fn lsp_frame_parser_round_trips_generated_messages_at_all_splits() {
        let directory = tempfile::tempdir().unwrap();
        let paths = unmapped_paths(directory.path());
        let mut frames = Vec::new();
        let mut expected = Vec::new();
        for number in 0..8 {
            let value = serde_json::json!({"id": number, "jsonrpc": "2.0", "result": [null, {"text": format!("雪\n\"{{}}{number}")} ]});
            let body = serde_json::to_vec(&value).unwrap();
            let mut frame = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
            frame.extend(body);
            frames.extend_from_slice(&frame);
            expected.push(frame);
        }
        for size in 1..=64 {
            let mut stream = LspStream::new(paths.clone(), Direction::Incoming);
            let mut actual = Vec::new();
            for chunk in frames.chunks(size) {
                actual.extend(forwarded(stream.push(chunk).unwrap()));
            }
            stream.finish().unwrap();
            assert_eq!(actual, expected, "chunk size {size}");
        }
    }

    #[test]
    fn lsp_frame_parser_rejects_malformed_and_truncated_frames() {
        let directory = tempfile::tempdir().unwrap();
        let paths = unmapped_paths(directory.path());
        let oversized = format!("Content-Length: {}\r\n\r\n", MAX_BODY + 1);
        for frame in [
            &b"X-Other: 2\r\n\r\n{}"[..],
            &b"Content-Length: -1\r\n\r\n"[..],
            &b"Content-Length: 2\r\nContent-Length: 2\r\n\r\n{}"[..],
            &b"\xff\r\n\r\n"[..],
            oversized.as_bytes(),
        ] {
            let mut stream = LspStream::new(paths.clone(), Direction::Incoming);
            assert!(stream.push(frame).is_err(), "{frame:?}");
        }
        for frame in [
            &b"Content-Length: 2\r\n\r\n{"[..],
            &b"Content-Length: 2\r\n"[..],
        ] {
            let mut stream = LspStream::new(paths.clone(), Direction::Incoming);
            assert!(stream.push(frame).unwrap().is_empty());
            assert!(stream.push(b"").unwrap().is_empty());
            assert_eq!(
                stream.finish().unwrap_err().kind(),
                io::ErrorKind::InvalidData
            );
        }
        let mut stream = LspStream::new(paths, Direction::Incoming);
        assert!(stream.push(&vec![b'x'; MAX_HEADER + 3]).unwrap().is_empty());
        assert_eq!(
            stream.push(b"x").unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }

    /// REQ-9810: the client is answered as in a direct session, and the message
    /// goes no further. The next message does.
    #[test]
    fn an_invalid_message_of_the_client_is_answered_and_not_passed_on() {
        let directory = tempfile::tempdir().unwrap();
        let paths = unmapped_paths(directory.path());
        let deep = format!(
            r#"{{"jsonrpc":"2.0","id":5,"method":"m","params":{}{}}}"#,
            "[".repeat(200),
            "]".repeat(200)
        );
        let valid = br#"{"jsonrpc":"2.0","method":"m"}"#;
        for (body, code, id) in [
            ("!", -32700, Value::Null),
            (r#"{"id":4,"method":"m"}"#, -32600, 4.into()),
            (
                r#"{"jsonrpc":"2.0","id":4,"id":4,"method":"m"}"#,
                -32600,
                Value::Null,
            ),
            (&deep, -32600, 5.into()),
        ] {
            let mut stream = LspStream::new(paths.clone(), Direction::Incoming);
            let mut bytes = encode(body.as_bytes());
            bytes.extend(encode(valid));
            let messages = stream.push(&bytes).unwrap();
            let [Translated::Answer(answer), Translated::Forward(forward)] = &messages[..] else {
                panic!("{body}: {messages:?}");
            };
            assert_eq!(forward, &encode(valid));
            let (_, answer) = std::str::from_utf8(answer)
                .unwrap()
                .split_once("\r\n\r\n")
                .unwrap();
            let answer: Value = serde_json::from_str(answer).unwrap();
            assert_eq!(answer["error"]["code"], code, "{answer}");
            assert_eq!(answer["id"], id, "{answer}");
        }
    }

    /// REQ-9810: an invalid response of the client is answered, and the server's
    /// request that it names ends with the same error.
    #[test]
    fn an_invalid_response_of_the_client_ends_the_request_it_answers() {
        let directory = tempfile::tempdir().unwrap();
        let paths = unmapped_paths(directory.path());
        let deep = format!(
            r#"{{"jsonrpc":"2.0","id":4,"result":{}{}}}"#,
            "[".repeat(200),
            "]".repeat(200)
        );
        for body in [
            r#"{"jsonrpc":"2.0","id":4}"#,
            r#"{"id":4,"result":null}"#,
            &deep,
        ] {
            let mut stream = LspStream::new(paths.clone(), Direction::Incoming);
            let messages = stream.push(&encode(body.as_bytes())).unwrap();
            let [Translated::Answer(answer), Translated::Forward(failure)] = &messages[..] else {
                panic!("{body}: {messages:?}");
            };
            for (frame, id) in [(answer, Value::Null), (failure, 4.into())] {
                let (_, message) = std::str::from_utf8(frame)
                    .unwrap()
                    .split_once("\r\n\r\n")
                    .unwrap();
                let message: Value = serde_json::from_str(message).unwrap();
                assert_eq!(message["error"]["code"], -32600, "{message}");
                assert_eq!(message["id"], id, "{message}");
            }
        }
    }

    /// REQ-9810: an error report that can't be translated isn't answered, for
    /// that would be a report of a report.
    #[test]
    fn an_unreadable_report_is_dropped() {
        let directory = tempfile::tempdir().unwrap();
        let paths = unmapped_paths(directory.path());
        let report = format!(
            r#"{{"jsonrpc":"2.0","id":null,"error":{{"code":1,"message":"m"}},"extra":{}{}}}"#,
            "[".repeat(200),
            "]".repeat(200)
        );
        for direction in [Direction::Incoming, Direction::Outgoing] {
            let mut stream = LspStream::new(paths.clone(), direction);
            assert!(stream.push(&encode(report.as_bytes())).unwrap().is_empty());
        }
    }

    /// REQ-9810: an invalid message of the server isn't passed on, and a
    /// request it answers still gets a response.
    #[test]
    fn an_invalid_message_of_the_server_ends_the_request_it_answers() {
        let directory = tempfile::tempdir().unwrap();
        let paths = unmapped_paths(directory.path());
        let deep = format!(
            r#"{{"jsonrpc":"2.0","id":"r","result":{}{}}}"#,
            "[".repeat(200),
            "]".repeat(200)
        );
        for (body, answered) in [
            ("!", None),
            (r#"{"method":"m"}"#, None),
            (r#"{"jsonrpc":"2.0","id":"r"}"#, Some("r")),
            (&deep, Some("r")),
        ] {
            let mut stream = LspStream::new(paths.clone(), Direction::Outgoing);
            let messages = forwarded(stream.push(&encode(body.as_bytes())).unwrap());
            let failed = messages.first().map(|frame| {
                let (_, body) = std::str::from_utf8(frame)
                    .unwrap()
                    .split_once("\r\n\r\n")
                    .unwrap();
                let failure: Value = serde_json::from_str(body).unwrap();
                assert_eq!(failure["error"]["code"], -32603, "{failure}");
                failure["id"].as_str().unwrap().to_owned()
            });
            assert_eq!(failed.as_deref(), answered, "{body}");
        }
    }

    #[test]
    fn lsp_translation_rejects_duplicate_translated_uri_keys() {
        let directory = tempfile::tempdir().unwrap();
        let paths = unmapped_paths(directory.path());
        let uri = vlie_lsp_protocol::uri::from_path(
            &directory.path().canonicalize().unwrap().join("A.java"),
        )
        .0;
        let alternate = uri.replace("A.java", "%41.java");
        assert_ne!(uri, alternate);
        let mut message = serde_json::json!({"changes": {(uri): [], (alternate): []}});
        let error = translate_message(&mut message, &paths, Direction::Incoming).unwrap_err();
        assert!(
            error.to_string().contains("duplicate LSP object keys"),
            "{error}"
        );
    }

    #[test]
    fn display_stream_delivers_plain_bracketed_lines_and_rejects_invalid_utf8() {
        let directory = tempfile::tempdir().unwrap();
        let paths = unmapped_paths(directory.path());
        let mut stream = DisplayStream::new(paths.clone());
        assert_eq!(
            stream.push(b"[phase unclosed ordinary text\n").unwrap(),
            [b"[phase unclosed ordinary text\n".to_vec()]
        );
        assert!(stream.push(b"\xff\n").is_err());
        let mut stream = DisplayStream::new(paths);
        assert!(stream.push(b"\xff").unwrap().is_empty());
        assert!(stream.finish().is_err());
    }

    #[test]
    fn display_stream_rejects_a_complete_record_past_its_limit() {
        let directory = tempfile::tempdir().unwrap();
        let mut stream = DisplayStream::new(unmapped_paths(directory.path()));
        let mut record = vec![b'x'; MAX_RECORD];
        record.push(b'\n');
        assert!(stream.push(&record).is_err());
    }

    #[test]
    fn display_stream_preserves_generated_pretty_and_compact_records() {
        let directory = tempfile::tempdir().unwrap();
        let daemon = directory.path().canonicalize().unwrap();
        let client = Path::new("/workspace");
        let map = PathMap::new(&[format!("{}:{}", client.display(), daemon.display())]).unwrap();
        let paths = Arc::new(
            SessionPaths::attach(map, client.to_path_buf(), Path::new("."), &[], &[]).unwrap(),
        );
        let path = daemon.join("A.java").to_string_lossy().replace('\\', "/");
        let records: Vec<_> = (0..1024).map(|number| serde_json::json!({"file":path, "newText":format!("{path} 雪 {{[\"]}} {number}"), "count":number})).collect();
        let pretty = serde_json::to_string_pretty(&records).unwrap();
        assert!(pretty.len() > 64 * 1024);
        let compact = serde_json::to_string(&records[0]).unwrap();

        let mut mapped = records;
        for record in &mut mapped {
            record["file"] = Value::String("/workspace/A.java".into());
        }
        let mapped_pretty = serde_json::to_string_pretty(&mapped).unwrap();
        let mapped_compact = serde_json::to_string(&mapped[0]).unwrap();
        let complete_records = format!("{pretty}\n{compact}\n");
        let expected_records = format!("{mapped_pretty}\n{mapped_compact}\n");
        let mut stream = DisplayStream::new(paths.clone());
        assert_eq!(
            stream.push(complete_records.as_bytes()).unwrap().concat(),
            expected_records.as_bytes()
        );
        assert!(stream.finish().unwrap().is_empty());

        let input = format!("reading {path}\n{pretty}\n{compact}\nlast {path}");
        let expected_prefix = format!("reading /workspace/A.java\n{expected_records}");
        for size in [7, 127, 4096, 65536] {
            let mut stream = DisplayStream::new(paths.clone());
            let mut output = Vec::new();
            for chunk in input.as_bytes().chunks(size) {
                for record in stream.push(chunk).unwrap() {
                    output.extend(record);
                }
                assert_eq!(stream.scanned, stream.pending.len());
            }
            assert_eq!(output, expected_prefix.as_bytes(), "chunk size {size}");
            assert_eq!(
                stream.finish().unwrap(),
                b"last /workspace/A.java",
                "chunk size {size}"
            );
        }
    }

    #[test]
    fn maximum_lsp_header_accepts_every_delimiter_split() {
        let directory = tempfile::tempdir().unwrap();
        let paths = Arc::new(
            SessionPaths::attach(
                PathMap::new(&[]).unwrap(),
                directory.path().canonicalize().unwrap(),
                Path::new("."),
                &[],
                &[],
            )
            .unwrap(),
        );
        let body = br#"{"jsonrpc":"2.0","method":"m"}"#;
        let mut frame = format!("Content-Length: {}\r\nX-Padding: ", body.len()).into_bytes();
        frame.resize(MAX_HEADER, b'x');
        frame.extend(b"\r\n\r\n");
        frame.extend(body);
        for split in MAX_HEADER - 1..=MAX_HEADER + 4 {
            let mut stream = LspStream::new(paths.clone(), Direction::Incoming);
            let mut frames = forwarded(stream.push(&frame[..split]).unwrap());
            frames.extend(forwarded(stream.push(&frame[split..]).unwrap()));
            assert_eq!(frames, [encode(body)]);
            stream.finish().unwrap();
        }
        frame.insert(MAX_HEADER, b'x');
        let mut stream = LspStream::new(paths, Direction::Incoming);
        assert!(stream.push(&frame).is_err());
    }

    #[test]
    fn translates_fragmented_messages_and_edit_keys() {
        let directory = tempfile::tempdir().unwrap();
        let daemon = directory.path().canonicalize().unwrap();
        let client = if cfg!(windows) {
            Path::new(r"C:\workspace")
        } else {
            Path::new("/workspace")
        };
        let map = PathMap::new(&[format!("{}:{}", client.display(), daemon.display())]).unwrap();
        let paths = Arc::new(
            SessionPaths::attach(map, client.to_path_buf(), Path::new("."), &[], &[]).unwrap(),
        );
        let client_uri = vlie_lsp_protocol::uri::from_path(&client.join("A b.java")).0;
        let daemon_uri = vlie_lsp_protocol::uri::from_path(&daemon.join("A b.java")).0;
        let value = serde_json::json!({
            "jsonrpc": "2.0", "id": 1,
            "result": {"changes": {(client_uri.clone()): []}, "uri": client_uri}
        });
        let body = serde_json::to_vec(&value).unwrap();
        let mut input = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
        input.extend(body);
        let mut stream = LspStream::new(paths.clone(), Direction::Incoming);
        let mut frames = Vec::new();
        for chunk in input.chunks(3) {
            frames.extend(forwarded(stream.push(chunk).unwrap()));
        }
        stream.finish().unwrap();
        assert_eq!(frames.len(), 1);
        let frame = String::from_utf8(frames.pop().unwrap()).unwrap();
        let decoded: Value = serde_json::from_str(frame.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(decoded["result"]["uri"], daemon_uri);
        assert!(decoded["result"]["changes"].get(&daemon_uri).is_some());
        let mut stream = LspStream::new(paths, Direction::Outgoing);
        let reverse = forwarded(stream.push(frame.as_bytes()).unwrap());
        let reverse = String::from_utf8(reverse.into_iter().next().unwrap()).unwrap();
        let decoded: Value =
            serde_json::from_str(reverse.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(decoded, value);
    }

    #[test]
    fn file_uri_scheme_case_cannot_bypass_path_translation() {
        let directory = tempfile::tempdir().unwrap();
        let paths = unmapped_paths(directory.path());
        let ordinary = vlie_lsp_protocol::uri::from_path(&directory.path().join("A.java")).0;
        let alternate = ordinary.replacen("file:", "FILE:", 1);
        let mut message = serde_json::json!({"uri": alternate, "changes": {(alternate): []}});
        translate_message(&mut message, &paths, Direction::Incoming).unwrap();
        let canonical = vlie_lsp_protocol::uri::from_path(
            &directory.path().canonicalize().unwrap().join("A.java"),
        )
        .0;
        assert_eq!(message["uri"], canonical);
        assert!(message["changes"].get(&canonical).is_some());
    }

    #[test]
    fn file_scheme_translation_preserves_text_and_opaque_ids() {
        let directory = tempfile::tempdir().unwrap();
        let daemon = directory.path().canonicalize().unwrap();
        let client = if cfg!(windows) {
            Path::new(r"C:\workspace")
        } else {
            Path::new("/workspace")
        };
        let map = PathMap::new(&[format!("{}:{}", client.display(), daemon.display())]).unwrap();
        let paths = Arc::new(
            SessionPaths::attach(map, client.to_path_buf(), Path::new("."), &[], &[]).unwrap(),
        );
        let client_uri = vlie_lsp_protocol::uri::from_path(&client.join("A b.java")).0;
        let daemon_uri = vlie_lsp_protocol::uri::from_path(&daemon.join("A b.java")).0;
        for (direction, source, target) in [
            (Direction::Incoming, &client_uri, &daemon_uri),
            (Direction::Outgoing, &daemon_uri, &client_uri),
        ] {
            let alternate = source.replacen("file:", "File:", 1);
            let message = serde_json::json!({
                "jsonrpc": "2.0",
                "id": alternate,
                "method": "vlie/paths",
                "params": {
                    "token": alternate,
                    "title": "File: A b.java",
                    "name": alternate,
                    "data": {"File: display key": "File: ordinary display text"},
                    "uri": alternate,
                    "changes": {(alternate.as_str()): [{"annotationId": alternate}]},
                    "changeAnnotations": {(alternate.as_str()): {"label": "File: label"}},
                    "label": [{"value": alternate, "location": {
                        "uri": alternate, "range": {}
                    }}]
                }
            });
            let expected = serde_json::json!({
                "jsonrpc": "2.0",
                "id": alternate,
                "method": "vlie/paths",
                "params": {
                    "token": alternate,
                    "title": "File: A b.java",
                    "name": alternate,
                    "data": {"File: display key": "File: ordinary display text"},
                    "uri": target,
                    "changes": {(target): [{"annotationId": alternate}]},
                    "changeAnnotations": {(alternate.as_str()): {"label": "File: label"}},
                    "label": [{"value": alternate, "location": {
                        "uri": target, "range": {}
                    }}]
                }
            });
            let body = serde_json::to_vec(&message).unwrap();
            let mut input = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
            input.extend(body);
            let mut stream = LspStream::new(paths.clone(), direction);
            let mut frames = Vec::new();
            for chunk in input.chunks(3) {
                frames.extend(forwarded(stream.push(chunk).unwrap()));
            }
            stream.finish().unwrap();
            let [frame] = frames.as_slice() else {
                panic!("expected a translated frame for {source}");
            };
            let frame = std::str::from_utf8(frame).unwrap();
            let (header, body) = frame.split_once("\r\n\r\n").unwrap();
            assert_eq!(header, format!("Content-Length: {}", body.len()));
            let decoded: Value = serde_json::from_str(body).unwrap();
            assert_eq!(decoded, expected, "source {source}");
        }
    }

    #[test]
    fn malformed_file_uris_in_path_fields_and_maps_are_rejected() {
        let directory = tempfile::tempdir().unwrap();
        let paths = unmapped_paths(directory.path());
        for direction in [Direction::Incoming, Direction::Outgoing] {
            for mut message in [
                serde_json::json!({"uri": "File:relative.java"}),
                serde_json::json!({"targetUri": "File:relative.java"}),
                serde_json::json!({"changes": {"File:relative.java": []}}),
                serde_json::json!({"relatedDocuments": {"File:relative.java": {}}}),
                serde_json::json!({"data": {"uri": "File:///bad%ZZ.java"}}),
            ] {
                let error = translate_message(&mut message, &paths, direction).unwrap_err();
                assert!(error.to_string().contains("invalid file URI"), "{error}");
            }
        }
    }

    #[test]
    fn display_stream_keeps_multiline_edits_together() {
        let directory = tempfile::tempdir().unwrap();
        let daemon = directory.path().canonicalize().unwrap();
        let client = Path::new("/workspace");
        let map = PathMap::new(&[format!("{}:{}", client.display(), daemon.display())]).unwrap();
        let paths = Arc::new(
            SessionPaths::attach(map, client.to_path_buf(), Path::new("."), &[], &[]).unwrap(),
        );
        let path = daemon.join("A.java").to_string_lossy().replace('\\', "/");
        let input = serde_json::json!({"file": path, "newText": path});
        let body = format!("{}\n", serde_json::to_string_pretty(&input).unwrap());
        let mut stream = DisplayStream::new(paths);
        let mut output = Vec::new();
        for chunk in body.as_bytes().chunks(3) {
            for bytes in stream.push(chunk).unwrap() {
                output.extend(bytes);
            }
        }
        output.extend(stream.finish().unwrap());
        let value: Value = serde_json::from_slice(&output).unwrap();
        assert_eq!(value["file"], "/workspace/A.java");
        assert_eq!(value["newText"], path);
    }
}
