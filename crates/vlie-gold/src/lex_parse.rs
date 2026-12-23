// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Lex + parse stage for the gold writer.
//!
//! Produces `## Lexer [name]` and `## CST [name]` sections, and collects
//! lexer/parser/syntax analysis diagnostics.

use vlie_common::{Diagnostic, FileId, Language};
use vlie_parser::{AstNode, LexOutput};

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
        Language::Kotlin | Language::KotlinScript => run_kotlin(content, label),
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

/// The `## Lexer [label]` section alone: one row per token of `content`.
pub fn lexer_section(content: &str, language: Language, label: Option<&str>) -> String {
    match language {
        Language::Java => format_lexer_section(&vlie_parser::token_stream(content), content, label),
        Language::Kotlin | Language::KotlinScript => format_lexer_section(
            &vlie_parser::lexer::kotlin::token_stream(content),
            content,
            label,
        ),
        _ => format_header("Lexer", label),
    }
}

/// The `## CST [label]` section alone: the full-parse tree of `content`, read
/// as the file at logical `path`.
pub fn cst_section(path: &str, content: &str, language: Language, label: Option<&str>) -> String {
    let root = match language {
        Language::Java => vlie_parser::parse_java_at(path, content, vlie_parser::ParseMode::Full)
            .tree()
            .syntax()
            .clone(),
        Language::Kotlin | Language::KotlinScript => {
            vlie_parser::parse_kotlin(content, vlie_parser::ParseMode::Full)
                .tree()
                .syntax()
                .clone()
        }
        _ => return format_header("CST", label),
    };
    format_cst_section(&root, label)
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

fn run_kotlin(content: &str, label: Option<&str>) -> (Vec<Diagnostic>, String, String) {
    let lex = vlie_parser::lexer::kotlin::token_stream(content);
    let parse = vlie_parser::parse_kotlin(content, vlie_parser::ParseMode::Full);
    let root = parse.tree().syntax().clone();
    let parent_map = vlie_parser::analysis::ParentMap::build(&root);
    let checks = vlie_parser::analysis::builtin_syntax_checks(Language::Kotlin);
    let analysis_diags = vlie_parser::analysis::run_checks(
        &root,
        &parent_map,
        FileId::new(0),
        Language::Kotlin,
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
