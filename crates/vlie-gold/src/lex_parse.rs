// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Lex + parse stage for the gold writer.
//!
//! Produces `## Lexer [name]` and `## CST [name]` sections, and collects
//! lexer/parser/syntax analysis diagnostics.

use std::fmt::Write;

use vlie_common::{Diagnostic, FileId, Language};
use vlie_parser::{AstNode, LexOutput, ParseMode};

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
pub fn lexer_section(content: &str, language: Language, label: Option<&str>) -> String {
    let lex = match language {
        Language::Java => vlie_parser::token_stream(content),
        Language::Kotlin | Language::KotlinScript => {
            vlie_parser::lexer::kotlin::token_stream(content)
        }
        _ => return format_header("Lexer", label),
    };
    vlie_parser::lexer::test_utils::assert_lossless(&lex, content);
    vlie_parser::lexer::test_utils::assert_no_empty_tokens(&lex);
    let mut output = format_lexer_section(&lex, content, label);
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
pub fn cst_section(path: &str, content: &str, language: Language, label: Option<&str>) -> String {
    if language != Language::Java && !language.is_kotlin() {
        return format_header("CST", label);
    }
    let root = vlie_parser::parse_text(path, content, language, vlie_parser::ParseMode::Full).cst();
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
                ParseMode::Full => vlie_parser::queries::full_cst(db, file),
                ParseMode::Diet => vlie_parser::queries::diet_cst(db, file),
            };
            let heading = match writer.label(index) {
                Some(label) => format!("CST {mode:?} [{label}]"),
                None => format!("CST {mode:?}"),
            };
            let _ = writeln!(output, "\n## {heading}");
            let root = result.cst();
            assert_eq!(root.text().to_string(), fixture.content);
            output.push_str(&vlie_parser::parser::test_utils::debug_tree(&root));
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
    let lex = vlie_parser::token_stream(content);
    let parse = vlie_parser::parse_java_at(path, content, vlie_parser::ParseMode::Full);
    let root = parse.tree().syntax().clone();
    let parent_map = vlie_parser::analysis::ParentMap::build(&root);
    let checks = vlie_parser::analysis::builtin_syntax_checks(Language::Java);
    let analysis_diags = vlie_parser::analysis::run_checks(
        &root,
        &parent_map,
        FileId::new(0),
        Language::Java,
        checks,
        vlie_common::TargetVersions::default(),
    );
    let mut diags: Vec<Diagnostic> = Vec::new();
    diags.extend_from_slice(&lex.diagnostics);
    diags.extend_from_slice(parse.errors());
    diags.extend_from_slice(&analysis_diags);
    let cst = parse.tree().syntax().clone();
    (
        diags,
        format_lexer_section(&lex, content, label),
        format_cst_section(&cst, label),
    )
}

fn run_kotlin(
    path: &str,
    content: &str,
    language: Language,
    label: Option<&str>,
) -> (Vec<Diagnostic>, String, String) {
    let lex = vlie_parser::lexer::kotlin::token_stream(content);
    let parse = vlie_parser::parse_text(path, content, language, vlie_parser::ParseMode::Full);
    let root = parse.cst();
    let parent_map = vlie_parser::analysis::ParentMap::build(&root);
    let checks = vlie_parser::analysis::builtin_syntax_checks(language);
    let analysis_diags = vlie_parser::analysis::run_checks(
        &root,
        &parent_map,
        FileId::new(0),
        language,
        checks,
        vlie_common::TargetVersions::default(),
    );
    let mut diags: Vec<Diagnostic> = Vec::new();
    diags.extend_from_slice(&lex.diagnostics);
    diags.extend_from_slice(&parse.errors);
    diags.extend_from_slice(&analysis_diags);
    (
        diags,
        format_lexer_section(&lex, content, label),
        format_cst_section(&root, label),
    )
}

fn format_lexer_section(lex: &LexOutput, content: &str, label: Option<&str>) -> String {
    let mut s = format_header("Lexer", label);
    let mut offset = 0usize;
    for token in &lex.tokens {
        let len = token.len as usize;
        let text = if len == 0 {
            String::new()
        } else {
            let end = (offset + len).min(content.len());
            content[offset..end]
                .replace('\n', "\\n")
                .replace('\r', "\\r")
                .replace('\t', "\\t")
        };
        s.push_str(&format!(
            "{:<24} {:>5}  \"{}\"\n",
            format!("{:?}", token.kind),
            token.len,
            text
        ));
        offset += len;
    }
    s
}

fn format_cst_section(cst: &vlie_parser::SyntaxNode, label: Option<&str>) -> String {
    let mut s = format_header("CST", label);
    s.push_str(&vlie_parser::parser::test_utils::debug_tree(cst));
    s
}

fn format_header(section: &str, label: Option<&str>) -> String {
    match label {
        None => format!("\n## {section}\n"),
        Some(l) => format!("\n## {section} [{l}]\n"),
    }
}
