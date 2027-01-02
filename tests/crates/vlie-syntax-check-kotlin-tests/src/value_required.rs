// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::{GreenNode, GreenToken, NodeOrToken};
use vlie_core::{FileId, Language, TargetVersions};
use vlie_diagnostics::DiagnosticKind;
use vlie_syntax::analysis::{ParentMap, run_checks};
use vlie_syntax::parser::{AstNode, ParseMode, SyntaxNode};
use vlie_syntax_kind::SyntaxKind;

use super::assert_ranges;

#[test]
fn annotated_if_keeps_value_context() {
    for annotations in ["@A @B".to_owned(), "@A ".repeat(8)] {
        let statement = format!("fun f(x: Boolean) {{ {annotations} if (x) 1 }}");
        let value = format!("fun f(x: Boolean) {{ val y = {annotations} if (x) 1 }}");
        for (source, expected) in [(statement, &[][..]), (value, &["if (x) 1"][..])] {
            let parse = vlie_ast_kotlin::parse_kotlin(&source, ParseMode::Full);
            let expression = parse
                .tree()
                .syntax()
                .descendants()
                .find(|node| node.kind() == SyntaxKind::KT_IF_EXPR)
                .unwrap();
            assert_eq!(
                expression.parent().unwrap().kind(),
                SyntaxKind::KT_ANNOTATED_EXPR
            );
            assert_ranges(&source, DiagnosticKind::KInvalidIfAsExpression, expected);
        }
    }
}

#[test]
fn annotated_assignments_require_a_value_only_when_the_outer_expression_does() {
    for (source, expected) in [
        ("fun f() { var x = 0; @A @B\n x = 1 }", &[][..]),
        (
            "fun f() { var x = 0; val y = @A @B\n x = 1 }",
            &["x = 1"][..],
        ),
    ] {
        let parse = vlie_ast_kotlin::parse_kotlin(source, ParseMode::Full);
        let assignment = parse
            .tree()
            .syntax()
            .descendants()
            .find(|node| node.kind() == SyntaxKind::KT_ASSIGNMENT_STMT)
            .unwrap();
        assert_eq!(
            assignment.parent().unwrap().kind(),
            SyntaxKind::KT_ANNOTATED_EXPR
        );
        assert_ranges(
            source,
            DiagnosticKind::KAssignmentInExpressionContext,
            expected,
        );
    }
}

#[test]
fn is_value_required_walks_nested_annotated_exprs_iteratively() {
    let code = DiagnosticKind::KAssignmentInExpressionContext;
    let check = vlie_syntax_check_kotlin::all_checks()
        .iter()
        .find(|check| check.codes().contains(&code))
        .unwrap();

    for (source, requires_value) in [
        ("fun f() { var x = 0; @A\n x = 1 }", false),
        ("fun f() { var x = 0; val y = @A\n x = 1 }", true),
    ] {
        let parse = vlie_ast_kotlin::parse_kotlin(source, ParseMode::Full);
        let root = parse.tree().syntax().clone();
        let wrapper = root
            .descendants()
            .find(|node| node.kind() == SyntaxKind::KT_ANNOTATED_EXPR)
            .unwrap();
        let annotation = wrapper
            .children()
            .find(|node| node.kind() == SyntaxKind::KT_ANNOTATION)
            .unwrap();
        // Adjacent source annotations share one wrapper. Build the public CST
        // input explicitly to exercise repeated enclosing annotations.
        for depth in [1, 2, 8] {
            let mut nested = wrapper.green().to_owned();
            for _ in 1..depth {
                nested = GreenNode::new(
                    nested.kind(),
                    [
                        NodeOrToken::Node(annotation.green().to_owned()),
                        NodeOrToken::Token(GreenToken::new(
                            rowan::SyntaxKind(SyntaxKind::WHITESPACE as u16),
                            " ",
                        )),
                        NodeOrToken::Node(nested),
                    ],
                );
            }
            let root = SyntaxNode::new_root(wrapper.replace_with(nested));
            let assignment = root
                .descendants()
                .find(|node| node.kind() == SyntaxKind::KT_ASSIGNMENT_STMT)
                .unwrap();
            assert_eq!(
                assignment
                    .ancestors()
                    .skip(1)
                    .take_while(|node| node.kind() == SyntaxKind::KT_ANNOTATED_EXPR)
                    .count(),
                depth
            );
            let diagnostics = run_checks(
                &root,
                &ParentMap::build(&root),
                FileId::new(0),
                Language::Kotlin,
                std::slice::from_ref(check),
                TargetVersions::default(),
            );
            let actual: Vec<_> = diagnostics
                .iter()
                .map(|diagnostic| (diagnostic.kind, diagnostic.range))
                .collect();
            let expected = if requires_value {
                vec![(code, assignment.text_range())]
            } else {
                Vec::new()
            };
            assert_eq!(actual, expected, "{source}, depth {depth}");
        }
    }
}

#[test]
fn a_detached_annotation_wrapper_has_no_required_assignment_value() {
    let source = "fun f() { var x = 0; val y = @A\n x = 1 }";
    let code = DiagnosticKind::KAssignmentInExpressionContext;
    assert_ranges(source, code, &["x = 1"]);
    let parse = vlie_ast_kotlin::parse_kotlin(source, ParseMode::Full);
    let wrapper = parse
        .tree()
        .syntax()
        .descendants()
        .find(|node| node.kind() == SyntaxKind::KT_ANNOTATED_EXPR)
        .unwrap()
        .clone_subtree();
    let check = vlie_syntax_check_kotlin::all_checks()
        .iter()
        .find(|check| check.codes().contains(&code))
        .unwrap();
    let diagnostics = run_checks(
        &wrapper,
        &ParentMap::build(&wrapper),
        FileId::new(0),
        Language::Kotlin,
        std::slice::from_ref(check),
        TargetVersions::default(),
    );
    assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
}
