// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Presentation of CLI paths through the client's path map.

use serde_json::Value;
use vlie_common::{Backslash, RootSpelling};
use vlie_project::path_map::PathMap;

/// Translate path prefixes in CLI text, JSON and URI representations. Work on the original text
/// once, so a client prefix that overlaps another daemon prefix is never translated twice.
pub fn translate(text: &str, map: &PathMap) -> String {
    if map.is_empty() {
        return text.to_owned();
    }
    let roots = mapped_roots(map);
    let mut output = String::with_capacity(text.len());
    let mut consumed = 0;
    while consumed < text.len() {
        let remaining = &text[consumed..];
        let line_end = remaining
            .find('\n')
            .map_or(remaining.len(), |index| index + 1);
        let line = &remaining[..line_end];
        let trimmed = line.trim_start();
        if trimmed.starts_with(['{', '[', '"']) {
            match serde_json::from_str::<Value>(line) {
                Ok(mut value) => {
                    translate_value(&mut value, &roots);
                    output.push_str(&value.to_string());
                    let whitespace = &line[line.trim_end().len()..];
                    output.push_str(whitespace);
                    consumed += line_end;
                    continue;
                }
                Err(err) if err.is_eof() && trimmed.starts_with(['{', '[']) => {
                    let mut values =
                        serde_json::Deserializer::from_str(remaining).into_iter::<Value>();
                    if let Some(Ok(mut value)) = values.next() {
                        let end = values.byte_offset();
                        let tail = &remaining[end..];
                        let tail_end = tail.find('\n').map_or(tail.len(), |index| index + 1);
                        let whitespace = &tail[..tail_end];
                        if whitespace.trim().is_empty() {
                            translate_value(&mut value, &roots);
                            if remaining[..end].contains('\n') {
                                output.push_str(
                                    &serde_json::to_string_pretty(&value)
                                        .unwrap_or_else(|_| value.to_string()),
                                );
                            } else {
                                output.push_str(&value.to_string());
                            }
                            output.push_str(whitespace);
                            consumed += end + tail_end;
                            continue;
                        }
                    }
                }
                Err(_) => {}
            }
        }
        output.push_str(&translate_text(line, &roots));
        consumed += line_end;
    }
    output
}

/// Translate path-bearing values before an enclosing protocol frame is serialized.
pub fn translate_json(value: &mut Value, map: &PathMap) {
    if !map.is_empty() {
        translate_value(value, &mapped_roots(map));
    }
}

/// Precomputed classification of a [`MappedRoot`]'s daemon prefix so
/// `translate_text` does not re-parse [`RootSpelling`] at every word boundary.
#[derive(Clone, Copy, PartialEq, Eq)]
enum RootKind {
    Unix,
    Windows,
    Invalid,
}

/// One mapped directory in one of the forms in which output may name it.
pub(super) struct MappedRoot {
    /// The canonical directory of the daemon, or its URI. One of Unix is spelled as the text
    /// spells it, since it has no other spelling there.
    daemon: String,
    /// The same directory as the client names it, spelled in the same way.
    client: String,
    /// How the text writes backslashes.
    backslash: Backslash,
    /// Precomputed spelling kind of `daemon`.
    kind: RootKind,
}

/// Where a text names a mapped directory.
struct Named<'t> {
    /// The client's name of the directory, up to the separator of `rest`.
    client: String,
    /// The text after the directory.
    rest: &'t str,
    /// Whether the backslashes in the rest of the path are separators that the
    /// client doesn't know.
    foreign: bool,
}

/// Prepare the substitutions shared by text and JSON rendering, the deepest directory first.
pub(super) fn mapped_roots(map: &PathMap) -> Vec<MappedRoot> {
    let mut roots = Vec::new();
    for (client, daemon) in map.prefixes() {
        roots.extend(MappedRoot::of(
            &daemon.to_string_lossy(),
            &client.to_string_lossy(),
        ));
        roots.push(MappedRoot::new(
            vlie_lsp::uri::from_path(daemon).0,
            vlie_lsp::uri::from_path(client).0,
            Backslash::Plain,
        ));
    }
    sort(&mut roots);
    roots
}

fn sort(roots: &mut [MappedRoot]) {
    roots.sort_by_key(|root| std::cmp::Reverse(root.daemon.len()));
}

impl MappedRoot {
    fn new(daemon: String, client: String, backslash: Backslash) -> Self {
        let kind = match RootSpelling::of(&daemon) {
            Some(root) if root.is_windows() => RootKind::Windows,
            Some(_) => RootKind::Unix,
            None => RootKind::Invalid,
        };
        Self {
            daemon,
            client,
            backslash,
            kind,
        }
    }

    /// The canonical root `daemon`, in text that escapes backslashes and in text that doesn't.
    /// Escaped text comes first, as half of its separator is a plain one.
    fn of(daemon: &str, client: &str) -> [Self; 2] {
        let windows = RootSpelling::of(daemon).is_some_and(|root| root.is_windows());
        [Backslash::Escaped, Backslash::Plain].map(|backslash| {
            let spelled = |path: &str| {
                if windows || backslash == Backslash::Plain {
                    path.to_owned()
                } else {
                    escaped(path)
                }
            };
            Self::new(spelled(daemon), spelled(client), backslash)
        })
    }

    /// The directory at the start of `text`, if that names it or a path below it.
    fn named_by<'t>(&self, text: &'t str) -> Option<Named<'t>> {
        match self.kind {
            RootKind::Invalid => None,
            RootKind::Unix => self.named_by_unix(text),
            RootKind::Windows => self.named_by_windows(text),
        }
    }

    fn named_by_windows<'t>(&self, text: &'t str) -> Option<Named<'t>> {
        let daemon = RootSpelling::of(&self.daemon)?;
        let mut rest = daemon.strip(text, self.backslash)?;
        let separated = |text: &'t str| {
            text.strip_prefix('/')
                .or_else(|| text.strip_prefix(self.backslash.text()))
        };
        if daemon.is_volume() {
            let below = separated(rest)?;
            if below.starts_with(['/', '\\']) {
                return None;
            }
            if suffix_boundary(below) {
                rest = below;
            }
        } else if !suffix_boundary(rest) {
            return None;
        }
        // The first separator after the root counts too, as a drive has none of its own.
        let first = rest.len() - separated(rest).map_or(rest.len(), str::len);
        let written = &text[..text.len() - rest.len() + first];
        if self.backslash == Backslash::Escaped && !written.contains(self.backslash.text()) {
            return None;
        }
        let slashed = text[..text.len() - rest.len()].ends_with('/')
            || written
                .rfind(['/', '\\'])
                .is_some_and(|at| written[at..].starts_with('/'));
        let posix = self.client.starts_with('/') && !self.client.starts_with("//");
        let client = if slashed {
            self.client.replace('\\', "/")
        } else {
            self.client.clone()
        };
        let client = if first == 0 {
            client.as_str()
        } else {
            client.strip_suffix(['/', '\\']).unwrap_or(&client)
        };
        Some(Named {
            client: match self.backslash {
                Backslash::Plain => client.to_owned(),
                Backslash::Escaped => escaped(client),
            },
            rest,
            foreign: posix,
        })
    }

    /// A Unix directory or a URI has one name, and only `/` separates its parts.
    fn named_by_unix<'t>(&self, text: &'t str) -> Option<Named<'t>> {
        let parent = self.daemon.strip_suffix('/');
        let mut rest = text.strip_prefix(parent.unwrap_or(&self.daemon))?;
        if parent.is_some() {
            let below = rest.strip_prefix('/')?;
            if below.starts_with('/') {
                return None;
            }
            if suffix_boundary(below) {
                rest = below;
            }
        } else if !suffix_boundary(rest) {
            return None;
        }
        let client = if rest.starts_with('/') {
            self.client.strip_suffix('/').unwrap_or(&self.client)
        } else {
            &self.client
        };
        Some(Named {
            client: client.to_owned(),
            rest,
            foreign: false,
        })
    }
}

/// `text` as the inside of a JSON string.
fn escaped(text: &str) -> String {
    let quoted = Value::from(text).to_string();
    quoted[1..quoted.len() - 1].to_owned()
}

/// The rest of a Windows path that a POSIX client reads.
struct ForeignPath {
    backslash: Backslash,
    /// What closes the quotes or brackets around the path.
    closing: Option<char>,
    /// Whether the word at hand has started. A backslash that starts one is no separator.
    in_word: bool,
}

impl ForeignPath {
    fn new(backslash: Backslash, before: Option<char>) -> Self {
        let closing = match before {
            Some(quote @ ('"' | '\'' | '`')) => Some(quote),
            Some('(') => Some(')'),
            Some('[') => Some(']'),
            Some('{') => Some('}'),
            _ => None,
        };
        Self {
            backslash,
            closing,
            in_word: true,
        }
    }

    /// The rest of `text` after a separator that it starts with.
    fn separator<'t>(&self, text: &'t str) -> Option<&'t str> {
        self.in_word
            .then(|| text.strip_prefix(self.backslash.text()))
            .flatten()
    }

    /// Whether the path goes on with `ch`, which `after` follows. A Windows name may hold spaces,
    /// brackets and apostrophes.
    fn goes_on(&mut self, ch: char, after: &str) -> bool {
        if ch.is_control() || matches!(ch, '\\' | '"' | '<' | '>' | '|' | '*' | '?' | ':') {
            return false;
        }
        if self.closing == Some(ch)
            && !after.starts_with(|next: char| next.is_alphanumeric() || next == '\\')
        {
            return false;
        }
        if ch.is_whitespace() {
            self.in_word = false;
        } else if !matches!(ch, '\'' | '`' | '(' | '[' | '{') {
            self.in_word = true;
        }
        true
    }
}

fn translate_value(value: &mut Value, roots: &[MappedRoot]) {
    translate_value_in(value, roots, None);
}

fn translate_value_in(value: &mut Value, roots: &[MappedRoot], parent_key: Option<&str>) {
    match value {
        Value::String(text) => *text = translate_text(text, roots),
        Value::Array(values) => {
            for value in values {
                translate_value_in(value, roots, None);
            }
        }
        Value::Object(object) => {
            let previous = std::mem::take(object);
            for (key, mut value) in previous {
                // The replacement text of an edit and source excerpts belong to the source file,
                // even when a string happens to contain a daemon-side directory name.
                // SARIF `message.text` carries a diagnostic message rather than source text.
                let skip = match key.as_str() {
                    "text" => parent_key != Some("message"),
                    "newText" | "new_text" | "source" | "insertText" | "partial_ast" => true,
                    _ => false,
                };
                if !skip {
                    translate_value_in(&mut value, roots, Some(key.as_str()));
                }
                object.insert(translate_text(&key, roots), value);
            }
        }
        _ => {}
    }
}

/// Translate the contents of a single JSON string or plain-text record.
pub(super) fn translate_text(text: &str, roots: &[MappedRoot]) -> String {
    let mut output = String::with_capacity(text.len());
    let mut offset = 0;
    let mut boundary = true;
    let mut foreign: Option<ForeignPath> = None;
    while offset < text.len() {
        let tail = &text[offset..];
        if let Some(length) = csi_length(tail) {
            output.push_str(&tail[..length]);
            offset += length;
            boundary = true;
            foreign = None;
            continue;
        }
        let matched = boundary
            .then(|| {
                roots
                    .iter()
                    .find_map(|root| Some((root, root.named_by(tail)?)))
            })
            .flatten();
        if let Some((root, named)) = matched {
            output.push_str(&named.client);
            foreign = named
                .foreign
                .then(|| ForeignPath::new(root.backslash, text[..offset].chars().next_back()));
            offset = text.len() - named.rest.len();
            boundary = false;
        } else if let Some(rest) = foreign.as_ref().and_then(|path| path.separator(tail)) {
            output.push('/');
            offset = text.len() - rest.len();
            boundary = false;
        } else if let Some(escape) = escape_sequence(tail) {
            // An escaped line break or tab separates words as the character itself does.
            output.push_str(escape);
            offset += escape.len();
            boundary = escape != r"\\";
            foreign = None;
        } else if let Some(ch) = tail.chars().next() {
            output.push(ch);
            offset += ch.len_utf8();
            if foreign
                .as_mut()
                .is_some_and(|path| !path.goes_on(ch, &text[offset..]))
            {
                foreign = None;
            }
            boundary = ch.is_whitespace()
                || matches!(
                    ch,
                    '"' | '\'' | '`' | '(' | '[' | '{' | ':' | '=' | ',' | ';'
                );
        }
    }
    output
}

/// The escaped backslash, line break or tab that `text` starts with.
fn escape_sequence(text: &str) -> Option<&str> {
    [r"\\", r"\n", r"\r", r"\t"]
        .into_iter()
        .find(|escape| text.starts_with(escape))
}

fn suffix_boundary(suffix: &str) -> bool {
    let Some(ch) = suffix.chars().next() else {
        return true;
    };
    ch.is_whitespace()
        || matches!(
            ch,
            '/' | '\\' | '"' | '\'' | '`' | ':' | ')' | ']' | '}' | ','
        )
        || csi_length(suffix).is_some()
        || (matches!(ch, '.' | ';')
            && suffix[ch.len_utf8()..].chars().next().is_none_or(|next| {
                next.is_whitespace()
                    || matches!(next, '"' | '\'' | '`' | ')' | ']' | '}' | ',' | '\x1b')
            }))
}

/// The byte length of a complete ANSI control sequence introducer at the start of `text`.
fn csi_length(text: &str) -> Option<usize> {
    let rest = text.as_bytes().strip_prefix(b"\x1b[")?;
    for (index, byte) in rest.iter().enumerate() {
        match byte {
            0x40..=0x7e => return Some(index + 3),
            0x20..=0x3f => {}
            _ => return None,
        }
    }
    None
}

/// Translate a rendered output file using the validated policy the worker received.
///
/// # Errors
/// Returns an error when the worker policy cannot be decoded.
pub fn in_worker(text: &str) -> std::io::Result<String> {
    match vlie_project::path_map::SessionPaths::in_worker()? {
        Some(session) => Ok(translate(text, session.map())),
        None => Ok(text.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn translates_structured_paths_without_editing_source_content() {
        let directory = tempfile::tempdir().unwrap();
        let daemon = directory.path().canonicalize().unwrap();
        let map = PathMap::new(&[format!("/workspace:{}", daemon.display())]).unwrap();
        let daemon_path = daemon.join("A.java").to_string_lossy().replace('\\', "/");
        let daemon_uri = vlie_lsp::uri::from_path(&daemon.join("A.java")).0;
        let client_uri = vlie_lsp::uri::from_path(Path::new("/workspace/A.java")).0;
        let input = serde_json::json!({
            "file": daemon_path,
            "edit": {"changes": {(daemon_uri.clone()): [{"newText": daemon_path}]}},
            "message": format!("location {daemon_path}"),
            "source": daemon_path,
            "snippet": {"text": daemon_path},
            "artifactLocation": {"uri": daemon_uri},
            "partial_ast": {"text": daemon_path},
        });
        let mut expected = input.clone();
        expected["file"] = Value::String("/workspace/A.java".into());
        expected["message"] = Value::String("location /workspace/A.java".into());
        expected["artifactLocation"]["uri"] = Value::String(client_uri.clone());
        expected["edit"]["changes"] = serde_json::json!({(client_uri): [{"newText": daemon_path}]});
        for rendered in [
            input.to_string(),
            serde_json::to_string_pretty(&input).unwrap(),
        ] {
            let translated = translate(&rendered, &map);
            assert_eq!(
                serde_json::from_str::<Value>(&translated).unwrap(),
                expected
            );
        }
        let pretty = format!("{}\n", serde_json::to_string_pretty(&input).unwrap());
        let records = format!("{pretty}{}\n", input);
        let translated = translate(&records, &map);
        let decoded: Vec<_> = serde_json::Deserializer::from_str(&translated)
            .into_iter::<Value>()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(decoded, [expected.clone(), expected]);
    }

    fn roots(mappings: &[(&str, &str)]) -> Vec<MappedRoot> {
        let mut roots: Vec<_> = mappings
            .iter()
            .flat_map(|(daemon, client)| MappedRoot::of(daemon, client))
            .collect();
        sort(&mut roots);
        roots
    }

    /// Checks `cases` as a bare path, within text, within escaped text and as a JSON value.
    fn check(daemon: &str, client: &str, cases: &[(&str, &str)]) {
        let roots = roots(&[(daemon, client)]);
        for (path, expected) in cases {
            assert_eq!(translate_text(path, &roots), *expected, "{path}");
            assert_eq!(
                translate_text(&format!("can't read {path}: denied"), &roots),
                format!("can't read {expected}: denied")
            );
            let quoted = |text: &str| format!("read {} twice\n", Value::from(text));
            assert_eq!(translate_text(&quoted(path), &roots), quoted(expected));
            let record = |path: &str| {
                serde_json::json!({
                    "file": path, "newText": path, "message": format!("in '{path}'"),
                })
            };
            let mut value = record(path);
            translate_value(&mut value, &roots);
            let mut wanted = record(expected);
            wanted["newText"] = Value::from(*path);
            assert_eq!(value, wanted);
        }
    }

    /// A Windows client gets its own root with the separators that the output has.
    #[test]
    fn translates_each_spelling_of_a_windows_root() {
        check(
            r"\\?\D:\work\a",
            r"C:\ws",
            &[
                (r"\\?\D:\work\a\b\A.java", r"C:\ws\b\A.java"),
                (r"\\?\D:/work/a/b/A.java", "C:/ws/b/A.java"),
                ("//?/D:/work/a/b/A.java", "C:/ws/b/A.java"),
                (r"D:\work\a\b\A.java", r"C:\ws\b\A.java"),
                ("d:/Work/a/b/A.java", "C:/ws/b/A.java"),
                (r"D:\work\a", r"C:\ws"),
                (r"D:\work\a-2\A.java", r"D:\work\a-2\A.java"),
                (r"E:\work\a\A.java", r"E:\work\a\A.java"),
            ],
        );
        check(
            r"\\?\UNC\host\share\a",
            r"\\client\ws",
            &[
                (r"\\?\UNC\host\share\a\b\K.kt", r"\\client\ws\b\K.kt"),
                (r"\\?\UNC\host\share/a/b/K.kt", "//client/ws/b/K.kt"),
                ("//?/UNC/host/share/a/b/K.kt", "//client/ws/b/K.kt"),
                (r"\\host\share\a\b\K.kt", r"\\client\ws\b\K.kt"),
                ("//host/share/a/b/K.kt", "//client/ws/b/K.kt"),
                (r"\\?\UNC\host\share/ab/K.kt", r"\\?\UNC\host\share/ab/K.kt"),
            ],
        );
    }

    /// On a POSIX client a backslash is part of a name, so no separator of the daemon stays.
    #[test]
    fn a_posix_client_gets_its_own_separators() {
        check(
            r"\\?\D:\work\a",
            "/ws",
            &[
                (r"\\?\D:\work\a\b\A.java", "/ws/b/A.java"),
                (r"\\?\D:/work/a/b/A.java", "/ws/b/A.java"),
                (r"D:\work\a\b\A.java", "/ws/b/A.java"),
                (r"D:/work/a\b\A.java", "/ws/b/A.java"),
                (
                    r"D:\work\a\My Dir (1)\it's\A.java",
                    "/ws/My Dir (1)/it's/A.java",
                ),
                (r"D:\work\a", "/ws"),
                (r"D:\work\ab\A.java", r"D:\work\ab\A.java"),
            ],
        );
        check(
            r"\\?\UNC\host\share\a",
            "/ws",
            &[
                (r"\\?\UNC\host\share\a\b\K.kt", "/ws/b/K.kt"),
                (r"\\?\UNC\host\share/a/b/K.kt", "/ws/b/K.kt"),
                (r"\\host\share\a\b\K.kt", "/ws/b/K.kt"),
            ],
        );
    }

    /// The path ends before other text whose backslashes mean something else.
    #[test]
    fn a_posix_client_keeps_backslashes_outside_the_path() {
        let roots = roots(&[(r"\\?\D:\w", "/ws"), (r"\\?\D:\lib", "/m2")]);
        for (text, expected) in [
            (r"D:\w\b\A.java:3: use '\n'", r"/ws/b/A.java:3: use '\n'"),
            (r"`D:\w\b\A.java` has \u0041", r"`/ws/b/A.java` has \u0041"),
            (r"D:\w\b\A.java holds '\t'", r"/ws/b/A.java holds '\t'"),
            (r"D:\w\b.jar;D:\lib\c.jar", "/ws/b.jar;/m2/c.jar"),
            (r"D:\w\b to E:\x\y", r"/ws/b to E:\x\y"),
            (r"D:\w\b and \\host\s\y", r"/ws/b and \\host\s\y"),
            (
                r#"{"a":"D:\\w\\b\\A.java\nD:\\w","#,
                r#"{"a":"/ws/b/A.java\n/ws","#,
            ),
            (r"E:\\nD:\\w", r"E:\\nD:\\w"),
        ] {
            assert_eq!(translate_text(text, &roots), expected);
        }
    }

    /// The root of a drive ends in a separator, and the client's root may too.
    #[test]
    fn a_whole_drive_is_joined_with_one_separator() {
        check(
            r"\\?\D:\",
            r"C:\ws",
            &[
                (r"\\?\D:\A.java", r"C:\ws\A.java"),
                (r"\\?\D:/b/A.java", "C:/ws/b/A.java"),
                (r"D:\b\A.java", r"C:\ws\b\A.java"),
                ("D:/A.java", "C:/ws/A.java"),
                (r"D:\", r"C:\ws"),
                (r"E:\A.java", r"E:\A.java"),
                ("D:A.java", "D:A.java"),
            ],
        );
        check(
            r"\\?\D:\",
            "/ws",
            &[
                (r"\\?\D:\b\A.java", "/ws/b/A.java"),
                (r"D:\A.java", "/ws/A.java"),
                (r"\\?\D:/A.java", "/ws/A.java"),
            ],
        );
        for (client, expected) in [("/", "/b/A.java"), (r"C:\", r"C:\b\A.java")] {
            check(r"\\?\D:\work", client, &[(r"D:\work\b\A.java", expected)]);
            check(r"\\?\D:\", client, &[(r"D:\b\A.java", expected)]);
        }
        check(
            r"\\?\UNC\host\share\",
            "/ws",
            &[
                (r"\\?\UNC\host\share\A.java", "/ws/A.java"),
                (r"\\?\UNC\host\share/b/A.java", "/ws/b/A.java"),
                (r"\\host\share2\A.java", r"\\host\share2\A.java"),
            ],
        );
        let nested = roots(&[(r"\\?\D:\", "/ws"), (r"\\?\D:\lib", "/m2")]);
        assert_eq!(translate_text(r"D:\lib\a.jar", &nested), "/m2/a.jar");
        assert_eq!(translate_text(r"D:\libs\a.jar", &nested), "/ws/libs/a.jar");
    }

    /// A Unix daemon keeps the backslashes of its names, also below `/`.
    #[test]
    fn a_unix_root_keeps_its_names() {
        check(
            "/",
            "/ws",
            &[
                ("/A.java", "/ws/A.java"),
                (r"/b\c/A.java", r"/ws/b\c/A.java"),
            ],
        );
        check("/w", "/", &[("/w/A.java", "/A.java"), ("/w2/A", "/w2/A")]);
        check(r"/w\x", "/ws", &[(r"/w\x/b\c", r"/ws/b\c")]);
        let whole = roots(&[("/", "/ws")]);
        for text in ["see https://example.com/a", "int a; // note"] {
            assert_eq!(translate_text(text, &whole), text);
        }
    }

    /// The URI of a drive or of `/` ends in the separator that its paths go on with.
    #[test]
    fn a_whole_drive_is_translated_in_uris() {
        let uri = |daemon: &str, client: &str| {
            [MappedRoot::new(
                daemon.into(),
                client.into(),
                Backslash::Plain,
            )]
        };
        for (daemon, client, text, expected) in [
            (
                "file:///D:/",
                "file:///ws",
                "file:///D:/A.java",
                "file:///ws/A.java",
            ),
            (
                "file:///",
                "file:///ws",
                "file:///A.java",
                "file:///ws/A.java",
            ),
            (
                "file:///w",
                "file:///",
                "file:///w/A.java",
                "file:///A.java",
            ),
            (
                "file:///D:/",
                "file:///ws",
                "file:///E:/A.java",
                "file:///E:/A.java",
            ),
        ] {
            assert_eq!(translate_text(text, &uri(daemon, client)), expected);
        }
    }

    #[test]
    fn translates_colored_and_punctuated_paths_without_matching_longer_names() {
        let directory = tempfile::tempdir().unwrap();
        let daemon = directory.path().canonicalize().unwrap();
        let daemon = daemon.to_string_lossy().replace('\\', "/");
        let roots = MappedRoot::of(&daemon, "/workspace");
        let text = format!(
            "\x1b[31m{daemon}\x1b[0m {daemon}. {daemon}; {daemon}.more {daemon}/A.java `{daemon}` `{daemon}/A.java`"
        );
        assert_eq!(
            translate_text(&text, &roots),
            format!(
                "\x1b[31m/workspace\x1b[0m /workspace. /workspace; {daemon}.more /workspace/A.java `/workspace` `/workspace/A.java`"
            )
        );
    }

    #[test]
    fn sarif_message_text_is_translated_while_snippet_and_document_text_are_skipped() {
        let directory = tempfile::tempdir().unwrap();
        let daemon = directory.path().canonicalize().unwrap();
        let map = PathMap::new(&[format!("/workspace:{}", daemon.display())]).unwrap();
        let daemon_path = daemon.join("A.java").to_string_lossy().replace('\\', "/");
        let sarif = serde_json::json!({
            "runs": [{
                "results": [{
                    "message": { "text": format!("error in {daemon_path}") },
                    "relatedLocations": [{
                        "id": 0,
                        "message": { "text": format!("declared in {daemon_path}") }
                    }],
                    "snippet": { "text": daemon_path },
                    "textDocument": { "text": daemon_path }
                }]
            }]
        });
        let translated = translate(&serde_json::to_string_pretty(&sarif).unwrap(), &map);
        let parsed: Value = serde_json::from_str(&translated).unwrap();
        let result = &parsed["runs"][0]["results"][0];
        assert_eq!(result["message"]["text"], "error in /workspace/A.java");
        assert_eq!(
            result["relatedLocations"][0]["message"]["text"],
            "declared in /workspace/A.java"
        );
        assert_eq!(result["snippet"]["text"], daemon_path);
        assert_eq!(result["textDocument"]["text"], daemon_path);
    }

    #[test]
    fn empty_path_map_returns_input_unchanged() {
        let map = PathMap::default();
        let text = "[partial analysis] /daemon/A.java\n{\"file\":\"/daemon/A.java\"}\n";
        assert_eq!(translate(text, &map), text);
    }

    #[test]
    fn non_json_bracketed_lines_translate_without_breaking_subsequent_lines() {
        use std::fmt::Write as _;
        let directory = tempfile::tempdir().unwrap();
        let daemon = directory.path().canonicalize().unwrap();
        let map = PathMap::new(&[format!("/workspace:{}", daemon.display())]).unwrap();
        let daemon_path = daemon.join("A.java").to_string_lossy().replace('\\', "/");
        let mut input = String::new();
        for i in 0..200 {
            let _ = writeln!(input, "[partial analysis {i}] {daemon_path}");
        }
        let _ = writeln!(input, "{{\"file\":\"{daemon_path}\"}}");
        let translated = translate(&input, &map);
        let lines: Vec<&str> = translated.lines().collect();
        assert_eq!(lines.len(), 201);
        assert_eq!(lines[0], "[partial analysis 0] /workspace/A.java");
        assert_eq!(lines[199], "[partial analysis 199] /workspace/A.java");
        let json: Value = serde_json::from_str(lines[200]).unwrap();
        assert_eq!(json["file"], "/workspace/A.java");
    }

    #[test]
    fn translate_property_idempotent_and_total_on_arbitrary_inputs() {
        let directory = tempfile::tempdir().unwrap();
        let daemon = directory.path().canonicalize().unwrap();
        let map = PathMap::new(&[format!("/client_ws:{}", daemon.display())]).unwrap();
        let daemon_path = daemon.join("A.java").to_string_lossy().replace('\\', "/");
        let alphabet = [
            "{", "}", "[", "]", "\"", "\\", "/", "\n", "\r", ":", ",", " ", "a",
            "\x1b[31m", "\x1b[0m", &daemon_path,
        ];
        let mut state: u64 = 0x5EED_CAFE_1234_5678;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for _ in 0..250 {
            let len = (next() % 24) as usize;
            let mut s = String::new();
            for _ in 0..len {
                s.push_str(alphabet[(next() as usize) % alphabet.len()]);
            }
            let once = translate(&s, &map);
            let twice = translate(&once, &map);
            assert_eq!(once, twice, "translate must be idempotent on disjoint roots: {s:?}");
        }
    }
}
