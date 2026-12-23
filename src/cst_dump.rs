// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlie check --dump-cst`: one file's concrete syntax tree as JSON, with no
//! workspace analysis.

use std::path::Path;

use rowan::{NodeOrToken, WalkEvent};
use serde_json::{Value, json};
use vlie_common::Language;
use vlie_parser::{AstNode, ParseMode, SyntaxNode, parse_java_at, parse_kotlin};
use vlie_vfs::SourceEncoding;

/// Why a file's tree could not be dumped.
#[derive(Debug, thiserror::Error)]
pub enum DumpCstError {
    /// The file could not be read.
    #[error("cannot read {path}: {source}")]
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
}

/// Reads `path` and returns its full-parse CST as a JSON tree.
///
/// Every node is `{"kind", "start", "end", "children"}`; a token is a leaf
/// with an empty `children`. Offsets are UTF-8 byte offsets into the decoded
/// text. Syntax errors do not fail the dump: they appear as error nodes.
pub fn dump_cst(path: &Path) -> Result<Value, DumpCstError> {
    let shown = path.display().to_string();
    let bytes = std::fs::read(path).map_err(|source| DumpCstError::Read {
        path: shown.clone(),
        source,
    })?;
    let decoded = SourceEncoding::utf8().decode(&bytes);
    if decoded.undecodable.is_some() {
        return Err(DumpCstError::Undecodable(shown));
    }
    let language = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map_or(Language::Unknown, Language::from_extension);
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let root = match language {
        Language::Java => parse_java_at(file_name, &decoded.text, ParseMode::Full)
            .tree()
            .syntax()
            .clone(),
        Language::Kotlin | Language::KotlinScript => parse_kotlin(&decoded.text, ParseMode::Full)
            .tree()
            .syntax()
            .clone(),
        _ => return Err(DumpCstError::UnsupportedLanguage(shown)),
    };
    Ok(node_json(&root))
}

/// Serializes `root` from a preorder walk with an explicit stack, so a deeply
/// nested tree cannot overflow the call stack.
fn node_json(root: &SyntaxNode) -> Value {
    let mut open_nodes: Vec<Value> = Vec::new();
    for event in root.preorder_with_tokens() {
        match event {
            WalkEvent::Enter(NodeOrToken::Node(node)) => open_nodes.push(open(&node)),
            WalkEvent::Enter(NodeOrToken::Token(token)) => {
                let leaf = json!({
                    "kind": format!("{:?}", token.kind()),
                    "start": u32::from(token.text_range().start()),
                    "end": u32::from(token.text_range().end()),
                    "children": [],
                });
                push_child(&mut open_nodes, leaf);
            }
            WalkEvent::Leave(NodeOrToken::Node(_)) => {
                if let Some(done) = open_nodes.pop() {
                    if open_nodes.is_empty() {
                        return done;
                    }
                    push_child(&mut open_nodes, done);
                }
            }
            WalkEvent::Leave(NodeOrToken::Token(_)) => {}
        }
    }
    Value::Null
}

fn open(node: &SyntaxNode) -> Value {
    json!({
        "kind": format!("{:?}", node.kind()),
        "start": u32::from(node.text_range().start()),
        "end": u32::from(node.text_range().end()),
        "children": [],
    })
}

fn push_child(open_nodes: &mut [Value], child: Value) {
    if let Some(Value::Array(children)) = open_nodes
        .last_mut()
        .and_then(|parent| parent.get_mut("children"))
    {
        children.push(child);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dump(name: &str, text: &str) -> Value {
        let dir = std::env::temp_dir().join(format!("vlie-cst-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create dir");
        let path = dir.join(name);
        std::fs::write(&path, text).expect("write file");
        let value = dump_cst(&path).expect("dump");
        std::fs::remove_dir_all(&dir).expect("clean up");
        value
    }

    #[test]
    fn java_root_covers_the_file_with_utf8_byte_offsets() {
        let text = "class A { String s = \"é\"; }\n";
        let tree = dump("A.java", text);
        assert_eq!(tree["start"], 0);
        assert_eq!(tree["end"], text.len());
        assert!(tree["children"].as_array().is_some_and(|c| !c.is_empty()));
    }

    #[test]
    fn kotlin_syntax_errors_still_dump() {
        let tree = dump("A.kt", "class ) { ] }\n");
        assert!(tree["end"].as_u64().is_some_and(|end| end > 0));
    }
}
