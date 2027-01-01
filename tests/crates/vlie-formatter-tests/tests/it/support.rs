// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What every formatter test shares: the fixture pairs and the check that
//! formatting changes only whitespace.

use std::path::{Path, PathBuf};

use rowan::NodeOrToken;
use vlie_core::Language;
use vlie_formatter::{FormatOptions, format_source_at};
use vlie_syntax::{ParseMode, SyntaxNode};
use vlie_syntax_kind::SyntaxKind;

/// A source file in `tests/fixtures/`.
pub struct Fixture {
    pub name: String,
    pub source: String,
}

pub fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

/// The fixtures in `tests/fixtures/`, by name. Subfolders hold inputs with a
/// format of their own.
pub fn fixtures() -> Vec<Fixture> {
    let mut fixtures: Vec<Fixture> = std::fs::read_dir(fixture_dir())
        .expect("the fixture folder is readable")
        .map(|entry| entry.expect("the fixture folder is readable").path())
        .filter(|path| path.is_file() && path.extension().is_none_or(|ext| ext != "gold"))
        .map(|path| {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .expect("a fixture has a UTF-8 name")
                .to_owned();
            Fixture {
                source: std::fs::read_to_string(&path).expect("a fixture is readable"),
                name,
            }
        })
        .collect();
    fixtures.sort_by(|a, b| a.name.cmp(&b.name));
    assert!(!fixtures.is_empty());
    fixtures
}

/// The language of the file `name`.
pub fn language(name: &str) -> Language {
    match name.rsplit_once('.') {
        Some((_, "java")) => Language::Java,
        Some((_, "kt")) => Language::Kotlin,
        Some((_, "kts")) => Language::KotlinScript,
        _ => panic!("{name} is no Java or Kotlin file"),
    }
}

/// Parses `source` as the file `name`.
pub fn parse(name: &str, source: &str) -> SyntaxNode {
    match language(name) {
        Language::Java => vlie_parser_java::parse_java_at_raw(name, source, ParseMode::Full).cst(),
        Language::Kotlin => vlie_parser_kotlin::parse_kotlin_raw(source, ParseMode::Full).cst(),
        Language::KotlinScript => {
            vlie_parser_kotlin::parse_kotlin_script_raw(source, ParseMode::Full).cst()
        }
        _ => vlie_syntax::ParseResult::empty().cst(),
    }
}

/// What formatting has to keep (`REQ-1420`, `REQ-1421`, `REQ-8203`).
#[derive(Debug, PartialEq, Eq)]
pub struct Code {
    pub tokens: Vec<String>,
    pub comments: Vec<String>,
    /// The kinds of all nodes, or nothing for a source with an `ERROR` region,
    /// whose recovery can depend on line breaks.
    pub shape: Vec<SyntaxKind>,
}

impl Code {
    pub fn of(name: &str, source: &str) -> Self {
        let mut code = Self {
            tokens: Vec::new(),
            comments: Vec::new(),
            shape: Vec::new(),
        };
        for element in parse(name, source).descendants_with_tokens() {
            match element {
                NodeOrToken::Node(node) => code.shape.push(node.kind()),
                NodeOrToken::Token(token) => match token.kind() {
                    SyntaxKind::LINE_COMMENT
                    | SyntaxKind::BLOCK_COMMENT
                    | SyntaxKind::DOC_COMMENT => {
                        code.comments.push(token.text().replace("\r\n", "\n"));
                    }
                    SyntaxKind::EOF => {}
                    kind if kind.is_trivia() => {}
                    _ => code.tokens.push(token.text().to_owned()),
                },
            }
        }
        if code.shape.contains(&SyntaxKind::ERROR) {
            code.shape.clear();
        }
        code
    }
}

/// Formats `source` as the file `name` and checks that the result holds the
/// same code and comments (`REQ-1421`) and formats to itself (`REQ-1420`).
pub fn format_lossless(name: &str, source: &str, options: &FormatOptions) -> String {
    let format = |text: &str| {
        format_source_at(name, text, language(name), options)
            .expect("the formatter supports the language")
            .code
    };
    let once = format(source);
    let width = options.line_width;
    let before = Code::of(name, source);
    let mut after = Code::of(name, &once);
    if before.shape.is_empty() {
        after.shape.clear();
    }
    assert_eq!(
        before, after,
        "formatting {name} at width {width} changed its code\n{source}\n->\n{once}"
    );
    assert_eq!(
        format(&once),
        once,
        "formatting {name} at width {width} is not idempotent\n{source}"
    );
    once
}
