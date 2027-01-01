// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlie check --dump-cst`: one file's concrete syntax tree as JSON, with no
//! workspace analysis.

use std::io::Write;
use std::path::Path;

use rowan::{NodeOrToken, WalkEvent};
use vlie_core::Language;
use vlie_parse_queries::{ParseMode, SyntaxNode, parse_text};
use vlie_vfs::SourceEncoding;

/// Why a file's tree could not be dumped.
#[derive(Debug, thiserror::Error)]
pub enum DumpCstError {
    /// The file could not be read.
    #[error("cannot read {path}")]
    Read {
        path: String,
        source: std::io::Error,
    },
    /// The file is binary or its text could not be decoded.
    #[error("{0} is not a decodable text file")]
    Undecodable(String),
    /// The file's extension names no language Vlie parses.
    #[error("cannot dump the CST of {0}: only Java and Kotlin files are parsed")]
    UnsupportedLanguage(String),
    /// The JSON could not be written to the output.
    #[error("cannot write the CST")]
    Write(#[source] std::io::Error),
}

/// Reads `path`, parses it with its language's full parse, and writes its CST
/// to `out` as JSON.
///
/// Every node is `{"kind", "start", "end", "children"}`; a token is a leaf
/// with an empty `children`. Offsets are UTF-8 byte offsets into the decoded
/// text. Syntax errors do not fail the dump: they appear as error nodes. The
/// JSON streams from a preorder walk, so neither writing nor dropping needs
/// stack proportional to the tree's depth.
///
/// # Errors
///
/// [`DumpCstError::Read`] when the file cannot be read,
/// [`DumpCstError::Undecodable`] when it is binary or not decodable text,
/// [`DumpCstError::UnsupportedLanguage`] when its extension names neither Java
/// nor Kotlin, and [`DumpCstError::Write`] when `out` fails.
pub fn dump_cst(path: &Path, out: &mut impl Write) -> Result<(), DumpCstError> {
    let shown = path.display().to_string();
    let language = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map_or(Language::Unknown, Language::from_extension);
    if language != Language::Java && !language.is_kotlin() {
        return Err(DumpCstError::UnsupportedLanguage(shown));
    }
    let bytes = std::fs::read(path).map_err(|source| DumpCstError::Read {
        path: shown.clone(),
        source,
    })?;
    let decoded = SourceEncoding::utf8().decode(&bytes);
    // Binary input decodes to empty text with no `undecodable` record.
    let has_content = !bytes.strip_prefix(UTF_8_BOM).unwrap_or(&bytes).is_empty();
    if decoded.undecodable.is_some() || (decoded.text.is_empty() && has_content) {
        return Err(DumpCstError::Undecodable(shown));
    }
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let root = parse_text(file_name, &decoded.text, language, ParseMode::Full).cst();
    write_json(&root, out).map_err(DumpCstError::Write)
}

const UTF_8_BOM: &[u8] = &[0xEF, 0xBB, 0xBF];

/// Streams `root` as JSON from a preorder walk. Kind names are identifiers,
/// so they need no escaping.
fn write_json(root: &SyntaxNode, out: &mut impl Write) -> std::io::Result<()> {
    // Whether the next element is the first child of the open node.
    let mut first = true;
    for event in root.preorder_with_tokens() {
        match event {
            WalkEvent::Enter(element) => {
                if !first {
                    out.write_all(b",")?;
                }
                let (kind, range) = match &element {
                    NodeOrToken::Node(node) => (node.kind(), node.text_range()),
                    NodeOrToken::Token(token) => (token.kind(), token.text_range()),
                };
                write!(
                    out,
                    "{{\"kind\":\"{kind:?}\",\"start\":{},\"end\":{},\"children\":[",
                    u32::from(range.start()),
                    u32::from(range.end()),
                )?;
                first = true;
                if element.as_token().is_some() {
                    out.write_all(b"]}")?;
                    first = false;
                }
            }
            WalkEvent::Leave(NodeOrToken::Node(_)) => {
                out.write_all(b"]}")?;
                first = false;
            }
            WalkEvent::Leave(NodeOrToken::Token(_)) => {}
        }
    }
    out.write_all(b"\n")
}
