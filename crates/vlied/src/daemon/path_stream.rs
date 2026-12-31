// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Translate complete LSP messages at the daemon session boundary. IPC chunks can split either
//! a header or a JSON body, and workspace edits can put file URIs in object keys.

use std::io;
use std::sync::Arc;

use serde_json::Value;
use vlie_project::path_map::SessionPaths;

mod translate;

use self::translate::translate_message;

/// The maximum buffered LSP message, including large document contents.
const MAX_MESSAGE: usize = 64 * 1024 * 1024;
/// Headers contain only metadata and must remain small.
const MAX_HEADER: usize = 8 * 1024;

#[derive(Copy, Clone)]
pub(super) enum Direction {
    Incoming,
    Outgoing,
}

/// A stream that may be split anywhere, including in the middle of a URI's UTF-8 bytes.
pub(super) struct LspStream {
    paths: Arc<SessionPaths>,
    direction: Direction,
    buffer: Vec<u8>,
    frame: LspFrame,
    #[cfg(test)]
    header_candidates: usize,
    #[cfg(test)]
    header_parses: usize,
    #[cfg(test)]
    compacted_bytes: usize,
}

/// Offsets are relative to the beginning of the unread frame.
#[derive(Clone, Copy)]
enum LspFrame {
    Header { scanned: usize },
    Body { start: usize, end: usize },
}

impl LspStream {
    pub(super) fn new(paths: Arc<SessionPaths>, direction: Direction) -> Self {
        Self {
            paths,
            direction,
            buffer: Vec::new(),
            frame: LspFrame::Header { scanned: 0 },
            #[cfg(test)]
            header_candidates: 0,
            #[cfg(test)]
            header_parses: 0,
            #[cfg(test)]
            compacted_bytes: 0,
        }
    }

    pub(super) fn push(&mut self, bytes: &[u8]) -> io::Result<Vec<Vec<u8>>> {
        self.buffer.extend_from_slice(bytes);
        let mut frames = Vec::new();
        let mut consumed = 0;
        loop {
            let unread = &self.buffer[consumed..];
            let (start, end) = match self.frame {
                LspFrame::Body { start, end } => (start, end),
                LspFrame::Header { scanned } => {
                    let Some(header_end) = unread[scanned..]
                        .windows(4)
                        .position(|bytes| {
                            #[cfg(test)]
                            {
                                self.header_candidates += 1;
                            }
                            bytes == b"\r\n\r\n"
                        })
                        .map(|offset| scanned + offset)
                    else {
                        // Up to three trailing bytes can be the beginning of
                        // the delimiter; earlier candidates have been checked.
                        if unread.len() > MAX_HEADER + 3 {
                            return Err(invalid("LSP header is too large"));
                        }
                        self.frame = LspFrame::Header {
                            scanned: unread.len().saturating_sub(3),
                        };
                        break;
                    };
                    if header_end > MAX_HEADER {
                        return Err(invalid("LSP header is too large"));
                    }
                    #[cfg(test)]
                    {
                        self.header_parses += 1;
                    }
                    let header =
                        std::str::from_utf8(&unread[..header_end]).map_err(io::Error::other)?;
                    let mut lengths = header.lines().filter_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("Content-Length")
                            .then_some(value.trim())
                    });
                    let length = lengths
                        .next()
                        .and_then(|length| length.parse::<usize>().ok())
                        .ok_or_else(|| invalid("invalid LSP Content-Length"))?;
                    if lengths.next().is_some() || length > MAX_MESSAGE {
                        return Err(invalid("invalid LSP Content-Length"));
                    }
                    let start = header_end + 4;
                    let end = start + length;
                    self.frame = LspFrame::Body { start, end };
                    (start, end)
                }
            };
            if unread.len() < end {
                break;
            }
            let mut message: Value =
                serde_json::from_slice(&unread[start..end]).map_err(io::Error::other)?;
            translate_message(&mut message, &self.paths, self.direction)?;
            let body = serde_json::to_vec(&message).map_err(io::Error::other)?;
            let mut frame = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
            frame.extend(body);
            frames.push(frame);
            consumed += end;
            self.frame = LspFrame::Header { scanned: 0 };
        }
        if consumed > 0 {
            #[cfg(test)]
            {
                self.compacted_bytes += self.buffer.len() - consumed;
            }
            // Move the unread suffix once, even when this chunk held many
            // frames. Its framing offsets remain relative to its start.
            self.buffer.drain(..consumed);
        }
        Ok(frames)
    }

    pub(super) fn finish(&self) -> io::Result<()> {
        if self.buffer.is_empty() {
            Ok(())
        } else {
            Err(invalid("truncated LSP message"))
        }
    }
}

/// A CLI stream containing path-bearing text and structured JSON records.
/// The framing cursor advances over new bytes only, including across chunks
/// that end inside a pretty-printed document or a UTF-8 character.
pub(super) struct DisplayStream {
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
    pub(super) fn new(paths: Arc<SessionPaths>) -> Self {
        Self {
            paths,
            pending: Vec::new(),
            scanned: 0,
            frame: DisplayFrame::default(),
        }
    }

    pub(super) fn push(&mut self, bytes: &[u8]) -> io::Result<Vec<Vec<u8>>> {
        self.pending.extend_from_slice(bytes);
        let mut consumed = 0;
        for index in self.scanned..self.pending.len() {
            let record = &self.pending[consumed..=index];
            if record.len() > MAX_MESSAGE {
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
        let translated = vlied::output::path_translation::translate(text, self.paths.map());
        self.pending.drain(..consumed);
        Ok(vec![translated.into_bytes()])
    }

    pub(super) fn finish(self) -> io::Result<Vec<u8>> {
        let text = std::str::from_utf8(&self.pending).map_err(io::Error::other)?;
        Ok(vlied::output::path_translation::translate(text, self.paths.map()).into_bytes())
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use vlie_project::path_map::PathMap;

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
            let value = serde_json::json!({"id": number, "result": [null, {"text": format!("雪\n\"{{}}{number}")} ]});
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
                actual.extend(stream.push(chunk).unwrap());
            }
            stream.finish().unwrap();
            assert_eq!(actual, expected, "chunk size {size}");
        }
    }

    #[test]
    fn lsp_framing_work_is_linear_across_chunk_boundaries() {
        let directory = tempfile::tempdir().unwrap();
        let paths = unmapped_paths(directory.path());
        let body = serde_json::to_vec(&serde_json::json!({"text": "x".repeat(4096)})).unwrap();
        let mut frame = format!(
            "Content-Length: {}\r\nX-Padding: {}",
            body.len(),
            "p".repeat(512)
        )
        .into_bytes();
        let header_len = frame.len();
        frame.extend_from_slice(b"\r\n\r\n");
        frame.extend_from_slice(&body);
        let mut expected = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
        expected.extend(body);

        for direction in [Direction::Incoming, Direction::Outgoing] {
            for size in [1, 7, 64] {
                let mut stream = LspStream::new(paths.clone(), direction);
                let mut frames = Vec::new();
                for chunk in frame.chunks(size) {
                    frames.extend(stream.push(chunk).unwrap());
                }
                stream.finish().unwrap();
                assert_eq!(frames.as_slice(), std::slice::from_ref(&expected));
                assert_eq!(stream.header_parses, 1, "chunk size {size}");
                assert_eq!(
                    stream.header_candidates,
                    header_len + 1,
                    "chunk size {size}"
                );
                assert_eq!(stream.compacted_bytes, 0);
            }

            for (split, parsed) in [(header_len / 2, 4), (header_len + 5, 5)] {
                let mut stream = LspStream::new(paths.clone(), direction);
                let mut coalesced = frame.repeat(4);
                coalesced.extend(&frame[..split]);
                let frames = stream.push(&coalesced).unwrap();
                assert_eq!(frames.len(), 4);
                assert!(frames.iter().all(|frame| frame == &expected));
                assert_eq!(stream.header_parses, parsed);
                assert_eq!(stream.compacted_bytes, split);
                assert_eq!(
                    stream.push(&frame[split..]).unwrap().as_slice(),
                    std::slice::from_ref(&expected)
                );
                stream.finish().unwrap();
                assert_eq!(stream.header_parses, 5);
                assert_eq!(stream.header_candidates, 5 * (header_len + 1));
            }
        }
    }

    #[test]
    fn lsp_frame_parser_rejects_malformed_and_truncated_frames() {
        let directory = tempfile::tempdir().unwrap();
        let paths = unmapped_paths(directory.path());
        let oversized = format!("Content-Length: {}\r\n\r\n", MAX_MESSAGE + 1);
        for frame in [
            &b"X-Other: 2\r\n\r\n{}"[..],
            &b"Content-Length: -1\r\n\r\n"[..],
            &b"Content-Length: 2\r\nContent-Length: 2\r\n\r\n{}"[..],
            &b"Content-Length: 1\r\n\r\n!"[..],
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
            let parsed = stream.header_parses;
            let candidates = stream.header_candidates;
            assert!(stream.push(b"").unwrap().is_empty());
            assert_eq!(stream.header_parses, parsed);
            assert_eq!(stream.header_candidates, candidates);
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

    #[test]
    fn lsp_translation_rejects_duplicate_translated_uri_keys() {
        let directory = tempfile::tempdir().unwrap();
        let paths = unmapped_paths(directory.path());
        let uri =
            vlie_lsp::uri::from_path(&directory.path().canonicalize().unwrap().join("A.java")).0;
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
        let mut record = vec![b'x'; MAX_MESSAGE];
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
        let mut frame = b"Content-Length: 2\r\nX-Padding: ".to_vec();
        frame.resize(MAX_HEADER, b'x');
        frame.extend(b"\r\n\r\n{}");
        for split in MAX_HEADER - 1..=MAX_HEADER + 4 {
            let mut stream = LspStream::new(paths.clone(), Direction::Incoming);
            let mut frames = stream.push(&frame[..split]).unwrap();
            frames.extend(stream.push(&frame[split..]).unwrap());
            assert_eq!(frames, [b"Content-Length: 2\r\n\r\n{}".to_vec()]);
            stream.finish().unwrap();
            assert_eq!(stream.header_candidates, MAX_HEADER + 1);
            assert_eq!(stream.header_parses, 1);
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
        let client_uri = vlie_lsp::uri::from_path(&client.join("A b.java")).0;
        let daemon_uri = vlie_lsp::uri::from_path(&daemon.join("A b.java")).0;
        let value = serde_json::json!({"result": {"changes": {(client_uri.clone()): []}, "uri": client_uri}});
        let body = serde_json::to_vec(&value).unwrap();
        let mut input = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
        input.extend(body);
        let mut stream = LspStream::new(paths.clone(), Direction::Incoming);
        let mut frames = Vec::new();
        for chunk in input.chunks(3) {
            frames.extend(stream.push(chunk).unwrap());
        }
        stream.finish().unwrap();
        assert_eq!(frames.len(), 1);
        let frame = String::from_utf8(frames.pop().unwrap()).unwrap();
        let decoded: Value = serde_json::from_str(frame.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(decoded["result"]["uri"], daemon_uri);
        assert!(decoded["result"]["changes"].get(&daemon_uri).is_some());
        let mut stream = LspStream::new(paths, Direction::Outgoing);
        let reverse = stream.push(frame.as_bytes()).unwrap();
        let reverse = String::from_utf8(reverse.into_iter().next().unwrap()).unwrap();
        let decoded: Value =
            serde_json::from_str(reverse.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(decoded, value);
    }

    #[test]
    fn file_uri_scheme_case_cannot_bypass_path_translation() {
        let directory = tempfile::tempdir().unwrap();
        let paths = unmapped_paths(directory.path());
        let ordinary = vlie_lsp::uri::from_path(&directory.path().join("A.java")).0;
        let alternate = ordinary.replacen("file:", "FILE:", 1);
        let mut message = serde_json::json!({"uri": alternate, "changes": {(alternate): []}});
        translate_message(&mut message, &paths, Direction::Incoming).unwrap();
        let canonical =
            vlie_lsp::uri::from_path(&directory.path().canonicalize().unwrap().join("A.java")).0;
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
        let client_uri = vlie_lsp::uri::from_path(&client.join("A b.java")).0;
        let daemon_uri = vlie_lsp::uri::from_path(&daemon.join("A b.java")).0;
        for (direction, source, target) in [
            (Direction::Incoming, &client_uri, &daemon_uri),
            (Direction::Outgoing, &daemon_uri, &client_uri),
        ] {
            let alternate = source.replacen("file:", "File:", 1);
            let message = serde_json::json!({
                "id": alternate,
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
            });
            let expected = serde_json::json!({
                "id": alternate,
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
            });
            let body = serde_json::to_vec(&message).unwrap();
            let mut input = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
            input.extend(body);
            let mut stream = LspStream::new(paths.clone(), direction);
            let mut frames = Vec::new();
            for chunk in input.chunks(3) {
                frames.extend(stream.push(chunk).unwrap());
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
