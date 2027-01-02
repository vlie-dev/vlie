// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J43006 `MutableStaticFinalCollection`: static-final collection field
//! mutation and read-only receiver detection.

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parse_queries::{AstNode, SyntaxNode, ast::java::ForEachStmt};
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_semantic_context::semantic::common::ident_text;

use super::{Advice, Shape};

/// Methods that read a collection or map without changing it, or handing out
/// a view that can. A use of the field any other way counts as a mutation.
const READ_ONLY_METHODS: &[&str] = &[
    "contains",
    "containsAll",
    "containsKey",
    "containsValue",
    "equals",
    "forEach",
    "get",
    "getOrDefault",
    "hashCode",
    "indexOf",
    "isEmpty",
    "lastIndexOf",
    "size",
    "stream",
    "toString",
];

impl Advice<'_, '_> {
    /// J43006 on each declarator of `decl` that a mutable collection
    /// initializes and nothing in the file mutates.
    pub(super) fn mutable_static_final(
        &self,
        root: &SyntaxNode,
        decl: &SyntaxNode,
        out: &mut Vec<Diagnostic>,
    ) {
        for declarator in decl
            .children()
            .filter(|c| c.kind() == SyntaxKind::DECLARATOR)
        {
            let Some(name) = declarator
                .children()
                .find(|c| c.kind() == SyntaxKind::NAME)
                .and_then(|n| ident_text(&n))
            else {
                continue;
            };
            if Self::has_array_suffix(&declarator) {
                continue;
            }
            let Some(init) = declarator
                .children()
                .find(|c| c.kind() == SyntaxKind::NEW_EXPR)
            else {
                continue;
            };
            if init.children().any(|c| c.kind() == SyntaxKind::CLASS_BODY) {
                continue;
            }
            let created = init
                .children()
                .find(|c| c.kind() == SyntaxKind::CLASS_TYPE)
                .map(|c| self.shape(&c));
            if !matches!(created, Some(Shape::Container { .. }))
                || self
                    .mutated
                    .get_or_init(|| mutated_names(root))
                    .contains(&name)
            {
                continue;
            }
            out.push(Diagnostic::with_args(
                DiagnosticKind::MutableStaticFinalCollection,
                init.text_range(),
                [SmolStr::from(name)],
            ));
        }
    }
}

/// Names the file uses for anything but reading a collection with a method of
/// [`READ_ONLY_METHODS`]. A use of a local or a parameter of the same name
/// counts as one, which keeps the advice silent where it can't tell.
fn mutated_names(root: &SyntaxNode) -> FxHashSet<String> {
    root.descendants()
        .filter(|n| n.kind() == SyntaxKind::NAME_REF)
        .filter(|reference| !is_read_only_receiver(reference))
        .filter_map(|reference| ident_text(&reference))
        .collect()
}

/// Whether the name `reference` is the receiver of a call to a method of
/// [`READ_ONLY_METHODS`] or the iterable of an enhanced `for` statement.
fn is_read_only_receiver(reference: &SyntaxNode) -> bool {
    let Some(parent) = reference.parent() else {
        return false;
    };
    // `NAME` alone, or `this.NAME` and `Type.NAME`, where the name is the
    // last segment of a field access.
    let mut operand = match parent.kind() {
        SyntaxKind::NAME_EXPR => parent,
        SyntaxKind::FIELD_ACCESS_EXPR
            if parent
                .children()
                .filter(|c| c.kind() == SyntaxKind::NAME_REF)
                .last()
                .as_ref()
                == Some(reference) =>
        {
            parent
        }
        _ => return false,
    };
    // Parentheses do not change the receiver or iterable (JLS 15.8.5).
    while let Some(parent) = operand
        .parent()
        .filter(|p| p.kind() == SyntaxKind::PAREN_EXPR)
    {
        operand = parent;
    }
    // `for (T x : NAME)` only reads the collection, including a qualified
    // field access. Match the iterable, not another child of the loop.
    if operand
        .parent()
        .and_then(ForEachStmt::cast)
        .and_then(|loop_stmt| loop_stmt.iterable())
        .is_some_and(|iterable| iterable.syntax() == &operand)
    {
        return true;
    }
    let Some(access) = operand
        .parent()
        .filter(|p| p.kind() == SyntaxKind::FIELD_ACCESS_EXPR)
        .filter(|p| p.first_child().as_ref() == Some(&operand))
    else {
        return false;
    };
    let is_called = access.parent().is_some_and(|p| {
        p.kind() == SyntaxKind::CALL_EXPR && p.first_child().as_ref() == Some(&access)
    });
    is_called
        && access
            .children()
            .filter(|c| c.kind() == SyntaxKind::NAME_REF)
            .last()
            .and_then(|m| ident_text(&m))
            .is_some_and(|m| READ_ONLY_METHODS.contains(&m.as_str()))
}
