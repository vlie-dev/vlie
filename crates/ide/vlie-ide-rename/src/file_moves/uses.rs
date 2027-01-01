// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The top-level declarations of a file that moves, and how a use of one
//! names its package.

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_hir_queries::DefKind;
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, SourceFile, VlieDatabase};
use vlie_syntax_kind::SyntaxKind;

use super::package_of;
use crate::references::{Reference, ReferenceKind};

pub(super) fn is_callable(symbol: &DefKind<'_>) -> bool {
    matches!(symbol, DefKind::Function(_) | DefKind::Property(_))
}

pub(super) fn is_kotlin_use(db: &dyn Db, source: SourceFile, reference: &Reference) -> bool {
    source.language(db).is_kotlin()
        && matches!(
            reference.kind,
            ReferenceKind::Read | ReferenceKind::Write | ReferenceKind::Operator
        )
}

pub(super) struct PackageQualifier {
    pub(super) path: TextRange,
    pub(super) dot_end: TextSize,
}

fn previous_significant(token: &SyntaxToken) -> Option<SyntaxToken> {
    std::iter::successors(token.prev_token(), SyntaxToken::prev_token)
        .find(|token| !token.kind().is_trivia())
}

/// Whether something before `name` selects it, as `a` does in `a.name`.
pub(super) fn is_selected(name: &SyntaxToken) -> bool {
    previous_significant(name).is_some_and(|before| {
        matches!(
            before.kind(),
            SyntaxKind::DOT | SyntaxKind::SAFE_DOT | SyntaxKind::COLON_COLON
        )
    })
}

/// The package tokens before the reference, with a separate end for the
/// dot that disappears when a declaration moves into the default package.
/// An extension receiver can have the same spelling as the package.
pub(super) fn package_qualifier(
    db: &VlieDatabase,
    source: SourceFile,
    reference: &Reference,
    package: &str,
    callable: bool,
) -> Option<PackageQualifier> {
    if package.is_empty() {
        return None;
    }
    let root = SyntaxNode::new_root(
        vlie_parse_queries::queries::full_cst(db, source)
            .green()
            .clone(),
    );
    let member = crate::navigation::identifier_at(&root, reference.range.start())?;
    if member.text_range() != reference.range {
        return None;
    }
    let dot = previous_significant(&member).filter(|token| token.kind() == SyntaxKind::DOT)?;
    let mut segments = package.rsplit('.').peekable();
    let mut head = previous_significant(&dot)?;
    let end = head.text_range().end();
    while let Some(expected) = segments.next() {
        if head.kind() != SyntaxKind::IDENT || !crate::navigation::names(&head, expected) {
            return None;
        }
        let before = previous_significant(&head);
        if segments.peek().is_some() {
            let separator = before.filter(|token| token.kind() == SyntaxKind::DOT)?;
            head = previous_significant(&separator)?;
        } else if before
            .is_some_and(|token| matches!(token.kind(), SyntaxKind::DOT | SyntaxKind::SAFE_DOT))
        {
            return None;
        }
    }
    let start = head.text_range().start();
    if callable
        && crate::navigation::symbol_at(db, source, start)
            .is_some_and(|symbol| !matches!(symbol, DefKind::Package(_)))
    {
        return None;
    }
    Some(PackageQualifier {
        path: TextRange::new(start, end),
        dot_end: dot.text_range().end(),
    })
}

/// The top-level declarations of `file`, including every overload, and
/// its Kotlin facade class, which Java names.
pub(super) fn top_level(
    db: &VlieDatabase,
    file: SourceFile,
) -> Vec<(SmolStr, Option<DefKind<'_>>)> {
    let package = package_of(db, file);
    let mut names: Vec<(SmolStr, Option<DefKind<'_>>)> =
        crate::workspace_symbols::file_symbols(db, file)
            .iter()
            .filter(|s| s.container == package)
            .map(|s| {
                let symbol = crate::navigation::symbol_at(db, file, s.selection_range.start())
                    .filter(|s| {
                        matches!(s, DefKind::Type(_) | DefKind::TypeAlias(_)) || is_callable(s)
                    });
                (s.name.clone(), symbol)
            })
            .collect();
    if let Some(facade) = vlie_declaration_index::source_facade(db, file)
        && let Some(name) = facade.fqn(db).class_path.last().cloned()
        && !names
            .iter()
            .any(|(declared, symbol)| *declared == name && matches!(symbol, Some(DefKind::Type(_))))
    {
        names.push((name, Some(DefKind::Type(facade))));
    }
    names
}
