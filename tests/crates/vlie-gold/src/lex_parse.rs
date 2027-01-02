// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Lex + parse stage for the gold writer.
//!
//! Produces `## Lexer [name]` and `## CST [name]` sections, and collects
//! lexer/parser/syntax analysis diagnostics.

use std::fmt::Write;

use vlie_core::{FileId, Language};
use vlie_diagnostics::Diagnostic;
use vlie_parse_queries::{AstNode, LexOutput, ParseMode};

use crate::{GoldWriter, header::CstMode};

/// Run the lexer, parser, and syntax analysis on `content`.
///
/// `path` is the file's logical workspace path, which picks the parser's entry
/// point (a `module-info.java` is a module descriptor); `label` only names the
/// sections.
///
/// Returns:
/// - `Vec<Diagnostic>` — combined lexer + parser + syntax-analysis diagnostics
/// - `String` — formatted `## Lexer [label]` section (leading `\n`)
/// - `String` — formatted `## CST [label]` section (leading `\n`)
///
/// `label` is `None` for single-file fixtures (produces `## Lexer\n`),
/// or `Some("lib/Helper.kt")` for multi-file fixtures.
pub fn run(
    path: &str,
    content: &str,
    language: Language,
    label: Option<&str>,
) -> (Vec<Diagnostic>, String, String) {
    match language {
        Language::Java => run_java(path, content, label),
        Language::Kotlin | Language::KotlinScript => run_kotlin(path, content, language, label),
        _ => {
            // Unsupported language — no diagnostics, empty sections.
            (
                Vec::new(),
                format_header("Lexer", label),
                format_header("CST", label),
            )
        }
    }
}

/// The lexer dump: token kinds, original byte lengths and lexical diagnostics.
///
/// # Panics
/// Panics if token lengths do not reconstruct the source or a nonsynthetic
/// token is empty.
pub fn lexer_section(
    content: &str,
    language: Language,
    label: Option<&str>,
    fixture: &str,
) -> String {
    let lex = match language {
        Language::Java => vlie_parse_queries::token_stream(content),
        Language::Kotlin | Language::KotlinScript => {
            vlie_parse_queries::lexer::kotlin::token_stream(content)
        }
        _ => return format_header("Lexer", label),
    };
    let mut output = format_lexer_section(&lex, content, label, label.unwrap_or(fixture));
    if !lex.diagnostics.is_empty() {
        output.push_str(&format_header("Lexer diagnostics", label));
        for diagnostic in &lex.diagnostics {
            let _ = writeln!(
                output,
                "{} {} {:?}",
                diagnostic.code(),
                diagnostic.kind.name(),
                diagnostic.range
            );
        }
    }
    output
}

/// The `## CST [label]` section alone: the full-parse tree of `content`, read
/// as the file at logical `path`.
fn cst_section(path: &str, content: &str, language: Language, label: Option<&str>) -> String {
    if language != Language::Java && !language.is_kotlin() {
        return format_header("CST", label);
    }
    let root = vlie_parse_queries::parse_text(
        path,
        content,
        language,
        vlie_parse_queries::ParseMode::Full,
    )
    .cst();
    format_cst_section(&root, label)
}

/// Render a CST layer fixture using its selected parse modes, or the full
/// tree alone for fixtures without a `cst:` header.
///
/// # Panics
/// Panics if a selected parse tree fails to reconstruct the fixture source.
pub fn cst_layer(writer: &GoldWriter) -> String {
    let Some(mode) = writer.header().cst else {
        return (0..writer.files().len())
            .map(|index| {
                let file = &writer.files()[index];
                cst_section(
                    &writer.logical_path(index),
                    &file.content,
                    file.language,
                    writer.label(index),
                )
            })
            .collect();
    };

    let modes = match mode {
        CstMode::Full => &[ParseMode::Full][..],
        CstMode::Diet => &[ParseMode::Diet][..],
        CstMode::Both => &[ParseMode::Full, ParseMode::Diet][..],
    };
    let db = writer.test_db().db();
    let mut output = String::new();
    for (index, fixture) in writer.files().iter().enumerate() {
        let file = writer.source_file(index);
        for mode in modes {
            let result = match mode {
                ParseMode::Full => vlie_parse_queries::queries::full_cst(db, file),
                ParseMode::Diet => vlie_parse_queries::queries::diet_cst(db, file),
            };
            let heading = match writer.label(index) {
                Some(label) => format!("CST {mode:?} [{label}]"),
                None => format!("CST {mode:?}"),
            };
            let _ = writeln!(output, "\n## {heading}");
            let root = result.cst();
            assert_eq!(root.text().to_string(), fixture.content);
            output.push_str(&debug_tree(&root));
            let _ = writeln!(
                output,
                "\n## {heading} diagnostics (count: {})",
                result.errors.len()
            );
            for diagnostic in result.errors.iter() {
                write_parser_diagnostic(&mut output, diagnostic);
            }
        }
    }
    output
}

fn write_parser_diagnostic(output: &mut String, diagnostic: &Diagnostic) {
    let _ = write!(
        output,
        "{} {} {:?}",
        diagnostic.code(),
        diagnostic.kind.name(),
        diagnostic.range
    );
    if !diagnostic.args.is_empty() {
        let _ = write!(output, " args: {:?}", diagnostic.args);
    }
    if let Some(context) = &diagnostic.context {
        if !context.expected_tokens.is_empty() {
            let _ = write!(output, " expected_tokens: {:?}", context.expected_tokens);
        }
        if let Some(reported_at) = context.reported_at {
            let _ = write!(output, " reported_at: {reported_at:?}");
        }
    }
    output.push('\n');
}

fn run_java(path: &str, content: &str, label: Option<&str>) -> (Vec<Diagnostic>, String, String) {
    let lex = vlie_parse_queries::token_stream(content);
    let parse =
        vlie_parse_queries::parse_java_at(path, content, vlie_parse_queries::ParseMode::Full);
    let root = parse.tree().syntax().clone();
    let parent_map = vlie_parse_queries::analysis::ParentMap::build(&root);
    let checks = vlie_parse_queries::analysis::builtin_syntax_checks(Language::Java);
    let analysis_diags = vlie_parse_queries::analysis::run_checks(
        &root,
        &parent_map,
        FileId::new(0),
        Language::Java,
        checks,
        vlie_core::TargetVersions::default(),
    );
    let mut diags: Vec<Diagnostic> = Vec::new();
    diags.extend_from_slice(&lex.diagnostics);
    diags.extend_from_slice(parse.errors());
    diags.extend_from_slice(&analysis_diags);
    let cst = parse.tree().syntax().clone();
    (
        diags,
        format_lexer_section(&lex, content, label, label.unwrap_or(path)),
        format_cst_section(&cst, label),
    )
}

fn run_kotlin(
    path: &str,
    content: &str,
    language: Language,
    label: Option<&str>,
) -> (Vec<Diagnostic>, String, String) {
    let lex = vlie_parse_queries::lexer::kotlin::token_stream(content);
    let parse = vlie_parse_queries::parse_text(
        path,
        content,
        language,
        vlie_parse_queries::ParseMode::Full,
    );
    let root = parse.cst();
    let parent_map = vlie_parse_queries::analysis::ParentMap::build(&root);
    let checks = vlie_parse_queries::analysis::builtin_syntax_checks(language);
    let analysis_diags = vlie_parse_queries::analysis::run_checks(
        &root,
        &parent_map,
        FileId::new(0),
        language,
        checks,
        vlie_core::TargetVersions::default(),
    );
    let mut diags: Vec<Diagnostic> = Vec::new();
    diags.extend_from_slice(&lex.diagnostics);
    diags.extend_from_slice(&parse.errors);
    diags.extend_from_slice(&analysis_diags);
    (
        diags,
        format_lexer_section(&lex, content, label, label.unwrap_or(path)),
        format_cst_section(&root, label),
    )
}

/// One aligned row per token. A section is checked for losslessness as it is
/// written (REQ-8931).
fn format_lexer_section(
    lex: &LexOutput,
    content: &str,
    label: Option<&str>,
    fixture: &str,
) -> String {
    let mut s = format_header("Lexer", label);
    let mut offset = 0usize;
    for token in &lex.tokens {
        let len = token.len as usize;
        assert!(
            len > 0,
            "the lexer must advance at byte {offset} ({fixture})"
        );
        let end = offset
            .checked_add(len)
            .filter(|&end| end <= content.len() && content.is_char_boundary(end))
            .unwrap_or_else(|| {
                panic!(
                    "the lexer produced an out-of-bounds or non-UTF-8-boundary token at byte {offset}..+{len} ({fixture})"
                )
            });
        let text = content[offset..end]
            .replace('\n', "\\n")
            .replace('\r', "\\r")
            .replace('\t', "\\t");
        s.push_str(&format!(
            "{:<24} {:>5}  \"{}\"\n",
            format!("{:?}", token.kind),
            token.len,
            text
        ));
        offset = end;
    }
    assert_eq!(
        offset,
        content.len(),
        "the lexer must keep every byte ({fixture})"
    );
    s
}

fn format_cst_section(cst: &vlie_parse_queries::SyntaxNode, label: Option<&str>) -> String {
    let mut s = format_header("CST", label);
    s.push_str(&debug_tree(cst));
    s
}

/// Format a syntax tree as an indented S-expression string for gold dumps.
fn debug_tree(node: &vlie_parse_queries::SyntaxNode) -> String {
    let mut buf = String::new();
    debug_tree_recursive(node, &mut buf, 0);
    buf
}

fn debug_tree_recursive(node: &vlie_parse_queries::SyntaxNode, buf: &mut String, indent: usize) {
    let padding = "  ".repeat(indent);
    let _ = writeln!(buf, "{}{:?}", padding, node.kind());
    for child in node.children_with_tokens() {
        match child {
            rowan::NodeOrToken::Node(n) => {
                debug_tree_recursive(&n, buf, indent + 1);
            }
            rowan::NodeOrToken::Token(t) => {
                let text = t.text();
                let _ = writeln!(buf, "{}  {:?} {:?}", padding, t.kind(), text);
            }
        }
    }
}

fn format_header(section: &str, label: Option<&str>) -> String {
    match label {
        None => format!("\n## {section}\n"),
        Some(l) => format!("\n## {section} [{l}]\n"),
    }
}
