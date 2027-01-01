// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Parser- and corpus-backed hooks supplied by `vlie-bench` to
//! `vlie-bench-servers::lsp` so the server comparison crate needs no compiler
//! crate dependencies.

use std::path::Path;

use vlie_bench_harness::facts::positions::{Expected, Site};
use vlie_bench_harness::facts::schema::Pos;
use vlie_bench_interactive::lsp::LspHooks;
use vlie_parse_queries::{ParseMode, SyntaxNode, parse_kotlin};
use vlie_syntax_kind::SyntaxKind;

use super::keystroke::keystroke_line;
use super::probe;

const DEFAULT_PROBES: &[&str] = &[
    "disruptor",
    "hikaricp",
    "vavr",
    "jackson-databind",
    "pmd",
    "hamkrest",
    "ktlint",
    "retrofit",
];

pub fn lsp_hooks() -> LspHooks {
    LspHooks {
        default_probes: DEFAULT_PROBES,
        language_for: probe::language_for,
        keystroke_line,
        kotlin_sites,
    }
}

/// Kotlin navigation expressions are distinct from imports, packages and
/// comments. Select only inside executable function or lambda bodies.
fn kotlin_sites(file: &Path, text: &str) -> Vec<Site> {
    let parse = parse_kotlin(text, ParseMode::Full);
    let root = SyntaxNode::new_root(parse.green().clone());
    let starts: Vec<usize> = std::iter::once(0)
        .chain(text.match_indices('\n').map(|(at, _)| at + 1))
        .collect();
    let line_of = |offset: usize| starts.partition_point(|&start| start <= offset) - 1;
    root.descendants()
        .filter(|node| {
            matches!(
                node.kind(),
                SyntaxKind::KT_DOT_EXPR | SyntaxKind::KT_SAFE_ACCESS_EXPR
            ) && node.ancestors().any(|ancestor| {
                matches!(
                    ancestor.kind(),
                    SyntaxKind::KT_BLOCK | SyntaxKind::KT_LAMBDA_EXPR
                )
            })
        })
        .filter_map(|node| {
            let name = node
                .children()
                .find(|child| child.kind() == SyntaxKind::KT_NAME_REF)?;
            let token = name
                .children_with_tokens()
                .filter_map(|element| element.into_token())
                .find(|token| token.kind() == SyntaxKind::IDENT)?;
            let offset = usize::from(token.text_range().start());
            let line = line_of(offset);
            if !node.ancestors().any(|ancestor| {
                matches!(
                    ancestor.kind(),
                    SyntaxKind::KT_BLOCK | SyntaxKind::KT_LAMBDA_EXPR
                ) && line_of(usize::from(ancestor.text_range().start())) < line
            }) {
                return None;
            }
            Some(Site {
                file: file.to_path_buf(),
                position: Pos(
                    u32::try_from(line).ok()?,
                    u32::try_from(text[starts[line]..offset].encode_utf16().count()).ok()?,
                ),
                expected: Expected::Label(token.text().to_string()),
            })
        })
        .collect()
}
