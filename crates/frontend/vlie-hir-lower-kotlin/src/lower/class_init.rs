// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What creating an instance of a Kotlin class or object runs of the class's
//! own, as the syntax it comes from.

use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use super::lower_kotlin::members::initialized_by_class;
use super::lower_kotlin::param_default_node;
use super::util::child_node;

/// Find a `by` delegation clause on a `KT_DELEGATION_SPECIFIER` in a single
/// pass: `None` when no `by` soft keyword is present, `Some(Some(expr))` when
/// a delegate expression follows `by`, and `Some(None)` for a malformed
/// trailing `by` with no expression.
pub(crate) fn supertype_by_delegate(specifier: &SyntaxNode) -> Option<Option<SyntaxNode>> {
    let mut seen_by = false;
    for child in specifier.children_with_tokens() {
        match child {
            rowan::NodeOrToken::Token(t)
                if !seen_by && t.kind() == SyntaxKind::IDENT && t.text() == "by" =>
            {
                seen_by = true;
            }
            rowan::NodeOrToken::Node(n) if seen_by => {
                return Some(Some(n));
            }
            _ => {}
        }
    }
    seen_by.then_some(None)
}

/// The parts of the class or object `class_node` that creating an instance
/// of it runs, in the order they run: each primary constructor parameter
/// with a default value (`KT_CLASS_PARAM`), each supertype with constructor
/// arguments or a delegate (`KT_DELEGATION_SPECIFIER`), then each property
/// that gets its value here (`KT_PROPERTY_DECL`) and each `init` block
/// (`KT_INIT_BLOCK`) as the body declares them. A property is read safely
/// only after the part that gives it its value, so the order matters.
///
/// Empty for a class whose initialization runs nothing of its own. An object
/// literal's superclass arguments belong to the expression that creates it,
/// in the body around it.
pub fn class_init_parts(class_node: &SyntaxNode) -> Vec<SyntaxNode> {
    let is_literal = class_node.kind() == SyntaxKind::KT_OBJECT_LITERAL;
    let within = |node: Option<SyntaxNode>| node.into_iter().flat_map(|n| n.children());
    let params = child_node(class_node, SyntaxKind::KT_PRIMARY_CONSTRUCTOR)
        .and_then(|constructor| child_node(&constructor, SyntaxKind::KT_CLASS_PARAM_LIST));
    let defaults = within(params).filter(|param| param_default_node(param).is_some());
    let supertypes =
        within(child_node(class_node, SyntaxKind::KT_SUPER_TYPE_LIST)).filter(|specifier| {
            if specifier.kind() != SyntaxKind::KT_DELEGATION_SPECIFIER {
                return false;
            }
            let has_args =
                !is_literal && child_node(specifier, SyntaxKind::KT_VALUE_ARG_LIST).is_some();
            has_args || supertype_by_delegate(specifier).is_some()
        });
    let members = within(child_node(class_node, SyntaxKind::KT_CLASS_BODY)).filter(|member| {
        match member.kind() {
            SyntaxKind::KT_INIT_BLOCK => true,
            SyntaxKind::KT_PROPERTY_DECL => initialized_by_class(member),
            _ => false,
        }
    });
    defaults.chain(supertypes).chain(members).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_parse_queries::{AstNode, ParseMode, parse_kotlin};

    /// The trimmed text of each part of the first class or object literal in
    /// `src`.
    fn parts(src: &str) -> Vec<String> {
        let parse = parse_kotlin(src, ParseMode::Full);
        let class = parse
            .tree()
            .syntax()
            .descendants()
            .find(|n| {
                matches!(
                    n.kind(),
                    SyntaxKind::KT_CLASS_DECL | SyntaxKind::KT_OBJECT_LITERAL
                )
            })
            .expect("a class");
        class_init_parts(&class)
            .iter()
            .map(|part| part.text().to_string().trim().to_owned())
            .collect()
    }

    /// REQ-6891: the parts run in the order they are listed.
    #[test]
    fn every_part_is_listed_in_the_order_it_runs() {
        assert_eq!(
            parts(
                "class C(a: Int, b: Int = 0) : Base(a), I by b, J {\n  val a: Int = 1\n  init { }\n  val b: Int\n  init { a }\n}"
            ),
            [
                "b: Int = 0",
                "Base(a)",
                "I by b",
                "val a: Int = 1",
                "init { }",
                "val b: Int",
                "init { a }"
            ]
        );
    }

    #[test]
    fn a_delegated_property_gets_its_value() {
        assert_eq!(
            parts("class C {\n  val a: Int by lazy { 1 }\n}"),
            ["val a: Int by lazy { 1 }"]
        );
    }

    /// `val x get() = 1` has no backing field, and an abstract or `lateinit`
    /// property gets no value either.
    #[test]
    fn a_property_without_a_value_is_not_a_part() {
        assert!(
            parts("abstract class C {\n  val x: Int get() = 1\n  abstract val y: Int\n  lateinit var z: String\n}")
                .is_empty()
        );
    }

    #[test]
    fn methods_and_secondary_constructors_are_not_parts() {
        assert_eq!(
            parts("class C {\n  fun m() {}\n  val a: Int = 1\n  constructor()\n}"),
            ["val a: Int = 1"]
        );
    }

    /// The creating expression evaluates an object literal's superclass
    /// arguments, not its initialization.
    #[test]
    fn an_object_literals_superclass_arguments_are_not_a_part() {
        assert_eq!(
            parts("val o = object : Base(1), I by d { val a = 1 }"),
            ["I by d", "val a = 1"]
        );
    }
}
