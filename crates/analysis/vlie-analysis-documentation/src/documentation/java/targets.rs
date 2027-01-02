// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What each reference of a Java file's documentation comments names,
//! resolved once a file. The doclint check, documentation links, hover and
//! the reference index read this one table.

use std::sync::Arc;

use rowan::{TextRange, TextSize};
use rustc_hash::FxHashMap;
use vlie_hir_queries::CstPtr;
use vlie_parse_queries::doc_comment::{
    DocItem, DocReference, comment_starting_at, starts_doc_comment,
};
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, SourceFile};
use vlie_syntax_kind::SyntaxKind;

use super::{JavaDocScope, JavaDocTarget};
use vlie_analysis_semantic_context::semantic::SemanticContext;

/// One reference of a comment and what it names.
#[derive(Clone, Debug, PartialEq, Eq, salsa::SalsaValue)]
pub struct ReferenceTarget<'db> {
    /// Where the reference stands in the file.
    pub range: TextRange,
    /// What it names.
    pub target: JavaDocTarget<'db>,
}

/// What the documentation references of a file name, keyed by the pointer of
/// the declaration each comment documents.
#[derive(Debug, Default, PartialEq, Eq, salsa::SalsaValue)]
pub struct DocReferenceTargets<'db> {
    declarations: FxHashMap<CstPtr, Vec<ReferenceTarget<'db>>>,
}

impl<'db> DocReferenceTargets<'db> {
    /// The references of the comments before the declaration at `pointer`.
    pub fn of(&self, pointer: &CstPtr) -> &[ReferenceTarget<'db>] {
        self.declarations.get(pointer).map_or(&[], Vec::as_slice)
    }

    /// The reference that spans `range`.
    pub fn at(&self, range: TextRange) -> Option<&JavaDocTarget<'db>> {
        self.iter()
            .find(|reference| reference.range == range)
            .map(|reference| &reference.target)
    }

    /// Every reference, in no fixed order.
    pub fn iter(&self) -> impl Iterator<Item = &ReferenceTarget<'db>> {
        self.declarations.values().flatten()
    }
}

/// The reference `item` of a comment that starts at `start` holds, with its
/// range in the file.
pub(in crate::documentation) fn reference_of<'a>(
    item: &DocItem<'a>,
    start: TextSize,
) -> Option<(&'a DocReference, TextRange)> {
    let reference = match item {
        DocItem::Reference { reference, .. } => Some(*reference),
        DocItem::Value { reference, .. } => *reference,
        DocItem::Param { .. } | DocItem::Return { .. } => None,
    }?;
    Some((reference, reference.range + start))
}

/// The declaration a comment that starts at `token` is read from: the one
/// around the code that follows it.
fn documented(token: &SyntaxToken) -> Option<SyntaxNode> {
    std::iter::successors(token.next_token(), SyntaxToken::next_token)
        .find(|t| !t.kind().is_trivia())?
        .parent_ancestors()
        .find(|n| {
            vlie_analysis_symbols::navigation::is_type_declaration(n.kind())
                || matches!(
                    n.kind(),
                    SyntaxKind::METHOD_DECL
                        | SyntaxKind::CONSTRUCTOR_DECL
                        | SyntaxKind::FIELD_DECL
                        | SyntaxKind::ENUM_CONSTANT
                        | SyntaxKind::MODULE_DECL
                        | SyntaxKind::PACKAGE_DECL
                )
        })
}

/// What every reference of `file`'s documentation comments names.
#[salsa::tracked(lru = 128, returns(clone))]
pub fn doc_reference_targets<'db>(
    db: &'db dyn Db,
    file: SourceFile,
) -> Arc<DocReferenceTargets<'db>> {
    let cx = SemanticContext::new(db, file);
    let mut targets = DocReferenceTargets::default();
    for token in cx
        .cst_root()
        .descendants_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .filter(starts_doc_comment)
    {
        db.unwind_if_revision_cancelled();
        let Some(comment) = comment_starting_at(&token).and_then(|c| c.parse()) else {
            continue;
        };
        let Some(declaration) = documented(&token) else {
            continue;
        };
        let start = token.text_range().start();
        let items = comment.items();
        let mut references = items
            .iter()
            .filter_map(|item| reference_of(item, start))
            .peekable();
        if references.peek().is_none() {
            continue;
        }
        let scope = JavaDocScope::new(&cx, &declaration);
        targets
            .declarations
            .entry(CstPtr::from_node(&declaration, TextSize::default()))
            .or_default()
            .extend(references.map(|(reference, range)| ReferenceTarget {
                range,
                target: scope.resolve(reference),
            }));
    }
    Arc::new(targets)
}

/// Set the memo capacity of [`doc_reference_targets`].
pub fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
    doc_reference_targets::set_lru_capacity(db, cap);
}
