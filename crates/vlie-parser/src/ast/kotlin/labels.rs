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
use vlie_common::SyntaxKind;

use crate::parser::SyntaxNode;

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
    name_child(labeled, SyntaxKind::KT_NAME).or_else(|| identifier(labeled))
}

/// The label that the `KT_LABEL` `label` of a jump or of `this` names.
#[must_use]
pub fn used_label(label: &SyntaxNode) -> Option<SmolStr> {
    name_child(label, SyntaxKind::KT_NAME_REF).or_else(|| identifier(label))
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
            SyntaxKind::KT_CALL_EXPR if parent.first_child().as_ref() != Some(&child) => {
                return callee_name(&parent);
            }
            SyntaxKind::KT_INFIX_EXPR => return identifier(&parent),
            SyntaxKind::KT_BINARY_EXPR
            | SyntaxKind::KT_PROPERTY_DECL
            | SyntaxKind::KT_PARAM
            | SyntaxKind::KT_FUN_DECL
            | SyntaxKind::KT_CLASS_BODY => return None,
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
        .map(|t| SmolStr::new(crate::identifier_name(t.text())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::AstNode;

    /// What the only `return@label` of `source` returns from: the kind of the
    /// function, or the other targets by name.
    fn target(source: &str) -> String {
        let parse = crate::parser::parse_kotlin(source, crate::parser::ParseMode::Full);
        let jump = parse
            .tree()
            .syntax()
            .descendants()
            .find(|n| n.kind() == SyntaxKind::KT_JUMP_EXPR)
            .expect("the source has a return");
        let label = jump
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_LABEL)
            .and_then(|l| used_label(&l))
            .expect("the return has a label");
        match return_target(&jump, &label) {
            ReturnTarget::Function(function) => format!("{:?}", function.kind()),
            other => format!("{other:?}"),
        }
    }

    #[test]
    fn a_lambda_answers_to_the_call_it_is_an_argument_of() {
        for source in [
            "fun f() { run { return@run } }",
            "fun f() { x.run { return@run } }",
            "fun f() { x?.run { return@run } }",
            "fun f() { run(1) { return@run } }",
            "fun f() { run<Int> { return@run } }",
            "fun f() { run<Int>(1) { return@run } }",
            "fun f() { run(b = { return@run }) }",
            "fun f() { run(({ return@run })) }",
            "fun f() { 1 run { return@run } }",
            "fun f() { `run` { return@run } }",
            "fun f() { run(if (c) { { return@run } } else null) }",
        ] {
            assert_eq!(target(source), "KT_LAMBDA_EXPR", "{source}");
        }
        assert_eq!(
            target("fun f() { run(fun() { return@run }) }"),
            "KT_ANONYMOUS_FUN_EXPR"
        );
    }

    #[test]
    fn a_label_replaces_the_name_of_the_call() {
        assert_eq!(target("fun f() { run l@{ return@l } }"), "KT_LAMBDA_EXPR");
        assert_eq!(
            target("val f = l@ fun() { return@l }"),
            "KT_ANONYMOUS_FUN_EXPR"
        );
        assert_eq!(target("fun f() { run l@{ return@run } }"), "Unresolved");
    }

    #[test]
    fn a_function_answers_to_its_name_from_the_lambdas_in_it() {
        assert_eq!(target("fun f() { run { return@f } }"), "KT_FUN_DECL");
        assert_eq!(target("fun f() { l@ fun g() { return@l } }"), "KT_FUN_DECL");
    }

    #[test]
    fn a_return_leaves_one_function_only() {
        for source in [
            "fun f() { fun g() { return@f } }",
            "fun f() { val g = fun() { return@f } }",
            "fun f() { object { init { return@f } } }",
        ] {
            assert_eq!(target(source), "OuterFunction", "{source}");
        }
    }

    #[test]
    fn a_label_on_anything_else_names_no_function() {
        for source in [
            "fun f() { l@ while (true) { return@l } }",
            "fun f() { l@ run { return@l } }",
        ] {
            assert_eq!(target(source), "NotAFunction", "{source}");
        }
    }

    #[test]
    fn operators_and_unnamed_functions_give_no_label() {
        for source in [
            "fun f() { 1 + { return@plus } }",
            "val p: Int get() { run { return@p 1 } }",
            "class K { init { run { return@K } } }",
            "fun f() { (run) { return@run } }",
            "fun f() { run(1)(2) { return@run } }",
        ] {
            assert_eq!(target(source), "Unresolved", "{source}");
        }
    }
}
