// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Non-recursive CST extraction helpers for Java `switch` lowering.
//!
//! Recursive switch lowering runs on the explicit heap stack in
//! `super::driver::switch`.

use la_arena::Idx;
use smallvec::SmallVec;
use vlie_parse_queries::ast::java;
use vlie_parse_queries::{AstNode, SyntaxNode};
use vlie_syntax_kind::SyntaxKind;

use crate::scopes::ScopeData;
use crate::{BindingId, PatId};

/// The switch scrutinee: the first child that is not a switch-structural node.
pub(super) fn selector_node(node: &SyntaxNode) -> Option<SyntaxNode> {
    node.children().find(|c| {
        !matches!(
            c.kind(),
            SyntaxKind::SWITCH_BODY | SyntaxKind::SWITCH_CASE | SyntaxKind::SWITCH_RULE
        )
    })
}

/// Whether a Java `switch` is lowered as a statement (whose arrow-rule
/// expressions are expression statements, JLS 14.11.1) or an expression
/// (whose arrow-rule expressions produce values).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum SwitchKind {
    Statement,
    Expression,
}

/// One colon-form group before its statements are lowered.
pub(super) struct RawGroup<'db> {
    pub(super) pat: PatId<'db>,
    pub(super) guard: Option<SyntaxNode>,
    pub(super) statements: Vec<SyntaxNode>,
    pub(super) bindings: SmallVec<[BindingId<'db>; 4]>,
    pub(super) label_scopes: SmallVec<[Idx<ScopeData<'db>>; 2]>,
    pub(super) keyword: Option<rowan::TextRange>,
    /// See [`vlie_hir_model::BodySourceMap::binding_pattern_heads`].
    pub(super) pattern_head: Option<(rowan::TextRange, bool)>,
    pub(super) case_range: Option<rowan::TextRange>,
}

/// Extract the `when` guard expression from a colon-form SWITCH_CASE, if present.
pub(super) fn extract_case_guard(case_node: &SyntaxNode) -> Option<SyntaxNode> {
    use rowan::NodeOrToken;
    let mut after_when = false;
    for item in case_node.children_with_tokens() {
        match item {
            NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT && t.text() == "when" => {
                after_when = true;
            }
            NodeOrToken::Token(t) if t.kind() == SyntaxKind::COLON => {
                break;
            }
            NodeOrToken::Node(n) if after_when => {
                return Some(n);
            }
            _ => {}
        }
    }
    None
}

/// Collect the statement/expression child nodes of a SWITCH_CASE (body only, no label/pattern).
pub(super) fn collect_case_body_nodes(case_node: &SyntaxNode) -> Vec<SyntaxNode> {
    use rowan::NodeOrToken;
    let mut after_colon = false;
    let mut after_when = false;
    let mut body: Vec<SyntaxNode> = Vec::new();

    for item in case_node.children_with_tokens() {
        match item {
            NodeOrToken::Token(t) => match t.kind() {
                SyntaxKind::COLON => {
                    after_colon = true;
                    after_when = false;
                }
                _ if !after_colon && t.kind() == SyntaxKind::IDENT && t.text() == "when" => {
                    after_when = true;
                }
                _ => {}
            },
            NodeOrToken::Node(n) if after_colon || java::Stmt::can_cast(n.kind()) => {
                after_colon = true;
                body.push(n);
            }
            NodeOrToken::Node(_) if after_when => {}
            NodeOrToken::Node(_) => {}
        }
    }
    body
}

/// The labels of a `SWITCH_CASE` or `SWITCH_RULE`: every node before the
/// `when`, `:` or `->` that ends them, and whether `default` is among them.
pub(super) fn case_labels(case_node: &SyntaxNode) -> (Vec<SyntaxNode>, bool) {
    use rowan::NodeOrToken;
    let mut labels = Vec::new();
    let mut default = false;
    for item in case_node.children_with_tokens() {
        match item {
            NodeOrToken::Token(t)
                if matches!(
                    t.kind(),
                    SyntaxKind::COLON | SyntaxKind::ARROW | SyntaxKind::SEMICOLON
                ) || (t.kind() == SyntaxKind::IDENT && t.text() == "when") =>
            {
                break;
            }
            NodeOrToken::Node(n) if n.kind() == SyntaxKind::EMPTY_STMT => break,
            NodeOrToken::Token(t) if t.kind() == SyntaxKind::DEFAULT_KW => default = true,
            NodeOrToken::Node(n) if java::Stmt::can_cast(n.kind()) => break,
            NodeOrToken::Node(n) => labels.push(n),
            NodeOrToken::Token(_) => {}
        }
    }
    (labels, default)
}

/// The first label of the colon-form case `case_node` when it is a pattern
/// and it or the case's `guard` declares a pattern variable.
pub(super) fn binding_pattern_head(
    case_node: &SyntaxNode,
    guard: Option<&SyntaxNode>,
) -> Option<rowan::TextRange> {
    let is_pattern = |n: &SyntaxNode| {
        matches!(
            n.kind(),
            SyntaxKind::TYPE_PATTERN | SyntaxKind::RECORD_PATTERN | SyntaxKind::UNNAMED_PATTERN
        )
    };
    let binds = |pattern: &SyntaxNode| {
        pattern
            .descendants()
            .filter(|d| d.kind() == SyntaxKind::NAME)
            .any(|name| {
                name.descendants_with_tokens()
                    .filter_map(|t| t.into_token())
                    .any(|t| t.kind() == SyntaxKind::IDENT && t.text() != "_")
            })
    };
    let (labels, _) = case_labels(case_node);
    let head = labels.first().filter(|l| is_pattern(l))?;
    let guard_binds = guard.is_some_and(|g| g.descendants().filter(is_pattern).any(|p| binds(&p)));
    (binds(head) || guard_binds).then(|| head.text_range())
}

/// The `case` or `default` keyword that opens a `SWITCH_CASE`.
pub(super) fn case_keyword(case_node: &SyntaxNode) -> Option<rowan::TextRange> {
    case_node
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| matches!(t.kind(), SyntaxKind::CASE_KW | SyntaxKind::DEFAULT_KW))
        .map(|t| t.text_range())
}
