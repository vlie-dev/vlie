// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Presentation of CLI paths through the client's path map.

use serde_json::Value;
use vlie_core::{Backslash, RootSpelling};
use vlie_sync_dispatch::path_map::PathMap;

/// Translate path prefixes in CLI text, JSON and URI representations. Work on the original text
/// once, so a client prefix that overlaps another daemon prefix is never translated twice.
pub fn translate(text: &str, map: &PathMap) -> String {
    if map.is_empty() {
        return text.to_owned();
    }
    let translator = PathTranslator::from_map(map);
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
                    translator.json(&mut value);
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
                            translator.json(&mut value);
                            output.push_str(
                                &serde_json::to_string_pretty(&value)
                                    .unwrap_or_else(|_| value.to_string()),
                            );
                            output.push_str(whitespace);
                            consumed += end + tail_end;
                            continue;
                        }
                    }
                }
                Err(_) => {}
            }
        }
        output.push_str(&translator.text(line));
        consumed += line_end;
    }
    output
}

/// Translate path-bearing values before an enclosing protocol frame is serialized.
pub fn translate_json(value: &mut Value, map: &PathMap) {
    if !map.is_empty() {
        PathTranslator::from_map(map).json(value);
    }
}

/// Prepared path substitutions in one output stream. Textual path prefixes
/// can be supplied independently of the current platform, and a session map
/// also supplies the corresponding URI spellings.
#[derive(Default)]
pub struct PathTranslator {
    roots: Vec<MappedRoot>,
}

impl PathTranslator {
    /// Prepare substitutions for daemon-side and client-side prefix spellings.
    /// A nonempty relative prefix is matched literally, like a Unix path or
    /// a URI. Absolute Windows paths accept all their equivalent spellings.
    /// Empty prefixes are ignored.
    pub fn from_spellings<'a>(prefixes: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        let mut roots: Vec<_> = prefixes
            .into_iter()
            .flat_map(|(daemon, client)| MappedRoot::of(daemon, client))
            .collect();
        sort(&mut roots);
        Self { roots }
    }

    /// Prepare all path and URI spellings from the authorized session map.
    pub fn from_map(map: &PathMap) -> Self {
        let mut roots = Vec::new();
        for (client, daemon) in map.prefixes() {
            roots.extend(MappedRoot::of(
                &daemon.to_string_lossy(),
                &client.to_string_lossy(),
            ));
            roots.push(MappedRoot {
                daemon: vlie_lsp_protocol::uri::from_path(daemon).0,
                client: vlie_lsp_protocol::uri::from_path(client).0,
                backslash: Backslash::Plain,
                kind: RootKind::Literal,
            });
        }
        sort(&mut roots);
        Self { roots }
    }

    /// Whether this translator has no mapped prefixes.
    pub fn is_empty(&self) -> bool {
        self.roots.is_empty()
    }

    /// Translate the contents of a single string or plain-text record.
    pub fn text(&self, text: &str) -> String {
        translate_text(text, &self.roots)
    }

    /// Translate path-bearing values and keys in a structured output record.
    pub fn json(&self, value: &mut Value) {
        translate_value(value, &self.roots);
    }
}

/// Precomputed classification of a `MappedRoot`'s daemon prefix so
/// `translate_text` does not re-parse [`RootSpelling`] at every word boundary.
#[derive(Clone, Copy, PartialEq, Eq)]
enum RootKind {
    Literal,
    Windows,
}

/// One mapped directory in one of the forms in which output may name it.
struct MappedRoot {
    /// The daemon's directory prefix in the form the text uses.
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

fn sort(roots: &mut [MappedRoot]) {
    roots.sort_by_key(|root| std::cmp::Reverse(root.daemon.len()));
}

impl MappedRoot {
    /// The root `daemon`, in text that escapes backslashes and in text that doesn't.
    /// Escaped text comes first, as half of its separator is a plain one.
    fn of<'a>(daemon: &'a str, client: &'a str) -> impl Iterator<Item = Self> + 'a {
        // Classify the original spelling, before escaping a literal backslash
        // that could otherwise look like a Windows UNC prefix.
        let kind = if RootSpelling::of(daemon).is_some_and(|root| root.is_windows()) {
            RootKind::Windows
        } else {
            RootKind::Literal
        };
        [Backslash::Escaped, Backslash::Plain]
            .into_iter()
            .filter(move |_| !daemon.is_empty())
            .map(move |backslash| {
                let spelled = |path: &str| {
                    if kind == RootKind::Windows || backslash == Backslash::Plain {
                        path.to_owned()
                    } else {
                        escaped(path)
                    }
                };
                Self {
                    daemon: spelled(daemon),
                    client: spelled(client),
                    backslash,
                    kind,
                }
            })
    }

    /// The directory at the start of `text`, if that names it or a path below it.
    fn named_by<'t>(&self, text: &'t str) -> Option<Named<'t>> {
        match self.kind {
            RootKind::Literal => self.named_by_literal(text),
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

    /// A literal prefix has one name, and only `/` separates its parts.
    fn named_by_literal<'t>(&self, text: &'t str) -> Option<Named<'t>> {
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
fn translate_text(text: &str, roots: &[MappedRoot]) -> String {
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
pub(super) fn in_worker(text: &str) -> std::io::Result<String> {
    match vlie_sync_dispatch::path_map::SessionPaths::in_worker()? {
        Some(session) => Ok(translate(text, session.map())),
        None => Ok(text.to_owned()),
    }
}
