// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a Kotlin `return@label` returns from.
//!
//! A label names the function it is written on, as in `label@ { }`. Without
//! one, a declared function answers to its own name, and a lambda or an
//! anonymous function to the name of the call it is an argument of, as in
//! `list.forEach { return@forEach }`. An accessor, a constructor and an
//! initializer block have no name to return to.

use smol_str::SmolStr;
use vlie_syntax_kind::SyntaxKind;

use vlie_syntax::parser::SyntaxNode;

/// What the label of a `return@label` names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReturnTarget {
    /// The lambda or function the `return` leaves.
    Function(SyntaxNode),
    /// A function that another function or class body separates from the
    /// `return`, which cannot leave both.
    OuterFunction,
    /// A labeled loop or other expression, which nothing returns from.
    NotAFunction,
    /// Nothing around the `return` has the label.
    Unresolved,
}

/// The function that the `return` expression `jump` names by `label`.
#[must_use]
pub fn return_target(jump: &SyntaxNode, label: &str) -> ReturnTarget {
    let mut crossed = false;
    for ancestor in jump.ancestors().skip(1) {
        let named = match ancestor.kind() {
            SyntaxKind::KT_LAMBDA_EXPR | SyntaxKind::KT_ANONYMOUS_FUN_EXPR => {
                explicit_label(&ancestor).or_else(|| argument_label(&ancestor))
            }
            SyntaxKind::KT_FUN_DECL => {
                explicit_label(&ancestor).or_else(|| name_child(&ancestor, SyntaxKind::KT_NAME))
            }
            _ => None,
        };
        if named.is_some_and(|named| named == label) {
            return if crossed {
                ReturnTarget::OuterFunction
            } else {
                ReturnTarget::Function(ancestor)
            };
        }
        crossed |= ends_returns(ancestor.kind());
    }
    let labels_other = jump.ancestors().skip(1).any(|ancestor| {
        ancestor.kind() == SyntaxKind::KT_LABELED_EXPR
            && defined_label(&ancestor).is_some_and(|name| name == label)
    });
    if labels_other {
        ReturnTarget::NotAFunction
    } else {
        ReturnTarget::Unresolved
    }
}

/// The label that the `KT_LABELED_EXPR` `labeled` defines.
#[must_use]
pub fn defined_label(labeled: &SyntaxNode) -> Option<SmolStr> {
    name_child(labeled, SyntaxKind::KT_NAME)
}

/// The label that the `KT_LABEL` `label` of a jump names.
#[must_use]
pub fn used_label(label: &SyntaxNode) -> Option<SmolStr> {
    name_child(label, SyntaxKind::KT_NAME_REF)
}

/// Whether no `return` inside a node of this kind leaves a function outside
/// it.
fn ends_returns(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::KT_FUN_DECL
            | SyntaxKind::KT_ANONYMOUS_FUN_EXPR
            | SyntaxKind::KT_GETTER
            | SyntaxKind::KT_SETTER
            | SyntaxKind::KT_SECONDARY_CONSTRUCTOR
            | SyntaxKind::KT_INIT_BLOCK
            | SyntaxKind::KT_CLASS_BODY
    )
}

/// The label written on `function`, with only parentheses and annotations
/// between them.
fn explicit_label(function: &SyntaxNode) -> Option<SmolStr> {
    let labeled = function.ancestors().skip(1).find(|n| {
        !matches!(
            n.kind(),
            SyntaxKind::KT_PAREN_EXPR | SyntaxKind::KT_ANNOTATED_EXPR
        )
    })?;
    (labeled.kind() == SyntaxKind::KT_LABELED_EXPR)
        .then(|| defined_label(&labeled))
        .flatten()
}

/// The name of the call that `function` is in an argument of. A value of an
/// operator, or of a declaration, is in no call's argument.
fn argument_label(function: &SyntaxNode) -> Option<SmolStr> {
    let mut child = function.clone();
    loop {
        let parent = child.parent()?;
        match parent.kind() {
            SyntaxKind::KT_CALL_EXPR => {
                return (parent.first_child().as_ref() != Some(&child))
                    .then(|| callee_name(&parent))
                    .flatten();
            }
            SyntaxKind::KT_INFIX_EXPR => {
                return (parent.first_child().as_ref() != Some(&child))
                    .then(|| identifier(&parent))
                    .flatten();
            }
            SyntaxKind::KT_LAMBDA_EXPR => return None,
            kind if ends_returns(kind) => return None,
            SyntaxKind::KT_BINARY_EXPR | SyntaxKind::KT_PROPERTY_DECL | SyntaxKind::KT_PARAM => {
                return None;
            }
            _ => child = parent,
        }
    }
}

/// The name of the function that the `KT_CALL_EXPR` `call` calls, through
/// the calls that hold only its type arguments or its parenthesized ones.
/// `None` for a call of any other value, whose name is `invoke`.
fn callee_name(call: &SyntaxNode) -> Option<SmolStr> {
    let mut callee = call.first_child()?;
    if !has_arguments(call) && has_arguments(&callee) && !has_lambda(&callee) {
        callee = callee.first_child()?;
    }
    if callee.kind() == SyntaxKind::KT_CALL_EXPR && !has_arguments(&callee) && !has_lambda(&callee)
    {
        callee = callee.first_child()?;
    }
    match callee.kind() {
        SyntaxKind::KT_NAME_EXPR | SyntaxKind::KT_DOT_EXPR | SyntaxKind::KT_SAFE_ACCESS_EXPR => {
            callee
                .children()
                .filter(|c| c.kind() == SyntaxKind::KT_NAME_REF)
                .last()
                .and_then(|name| identifier(&name))
        }
        _ => None,
    }
}

/// Whether the call `node` has a parenthesized argument list.
fn has_arguments(node: &SyntaxNode) -> bool {
    node.kind() == SyntaxKind::KT_CALL_EXPR
        && node
            .children()
            .any(|c| c.kind() == SyntaxKind::KT_VALUE_ARG_LIST)
}

/// Whether the call `node` has a lambda after its other arguments.
fn has_lambda(node: &SyntaxNode) -> bool {
    node.children().skip(1).any(|c| {
        matches!(
            c.kind(),
            SyntaxKind::KT_LAMBDA_EXPR
                | SyntaxKind::KT_LABELED_EXPR
                | SyntaxKind::KT_ANNOTATED_EXPR
        )
    })
}

fn name_child(node: &SyntaxNode, kind: SyntaxKind) -> Option<SmolStr> {
    node.children()
        .find(|c| c.kind() == kind)
        .and_then(|name| identifier(&name))
}

/// The first identifier token directly in `node`, without its backticks.
fn identifier(node: &SyntaxNode) -> Option<SmolStr> {
    node.children_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .find(|t| t.kind() == SyntaxKind::IDENT)
        .map(|t| SmolStr::new(vlie_lexing::identifier_name(t.text())))
}
