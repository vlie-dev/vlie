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

#[test]
fn empty_body_loops_still_require_a_value_for_conditions_and_iterables() {
    use DiagnosticKind as D;

    for (source, expected) in [
        ("fun f() { while (when {}); }", &["when {}"][..]),
        ("fun f() { do while (when {}) }", &["when {}"]),
        ("fun f() { for (x in when {}); }", &["when {}"]),
        ("fun f() { for ((a, b) in when {}); }", &["when {}"]),
        // With bodies present, the body is a statement and only the header requires a value.
        ("fun f() { while (true) when {} }", &[]),
        ("fun f() { do when {} while (true) }", &[]),
        ("fun f() { for (x in xs) when {} }", &[]),
        ("fun f() { for ((a, b) in xs) when {} }", &[]),
    ] {
        assert_ranges(source, D::KEmptyWhenExpression, expected);
    }
}

#[test]
fn loop_header_expr_helper_distinguishes_headers_bodies_and_recovered_assignments() {
    use vlie_ast_kotlin::loops::is_loop_header_expr;
    use vlie_syntax::parser::{AstNode, ParseMode};

    for (source, loop_kind, header_kind, body_kind) in [
        (
            "fun f(x: Int) { while (x = 1) y = 2 }",
            SyntaxKind::KT_WHILE_STMT,
            SyntaxKind::KT_ASSIGNMENT_STMT,
            Some(SyntaxKind::KT_ASSIGNMENT_STMT),
        ),
        (
            "fun f(x: Int) { while (x = 1); }",
            SyntaxKind::KT_WHILE_STMT,
            SyntaxKind::KT_ASSIGNMENT_STMT,
            None,
        ),
        (
            "fun f(x: Int) { do y = 2 while (x = 1) }",
            SyntaxKind::KT_DO_WHILE_STMT,
            SyntaxKind::KT_ASSIGNMENT_STMT,
            Some(SyntaxKind::KT_ASSIGNMENT_STMT),
        ),
        (
            "fun f(x: Int) { do while (x = 1) }",
            SyntaxKind::KT_DO_WHILE_STMT,
            SyntaxKind::KT_ASSIGNMENT_STMT,
            None,
        ),
        (
            "fun f(x: Int) { for (i in x = 1) y = 2 }",
            SyntaxKind::KT_FOR_STMT,
            SyntaxKind::KT_ASSIGNMENT_STMT,
            Some(SyntaxKind::KT_ASSIGNMENT_STMT),
        ),
        (
            "fun f(x: Int) { for ((a, b) in x = 1); }",
            SyntaxKind::KT_FOR_STMT,
            SyntaxKind::KT_ASSIGNMENT_STMT,
            None,
        ),
    ] {
        let root = vlie_ast_kotlin::parse_kotlin(source, ParseMode::Full)
            .tree()
            .syntax()
            .clone();
        let loop_node = root
            .descendants()
            .find(|n| n.kind() == loop_kind)
            .expect("loop node");
        let matching: Vec<_> = loop_node
            .children()
            .filter(|c| c.kind() == header_kind)
            .collect();
        match body_kind {
            Some(_) => {
                assert_eq!(matching.len(), 2, "{source}");
                let (header, body) = if loop_kind == SyntaxKind::KT_DO_WHILE_STMT {
                    (&matching[1], &matching[0])
                } else {
                    (&matching[0], &matching[1])
                };
                assert!(is_loop_header_expr(&loop_node, header), "{source}");
                assert!(!is_loop_header_expr(&loop_node, body), "{source}");
            }
            None => {
                assert_eq!(matching.len(), 1, "{source}");
                assert!(is_loop_header_expr(&loop_node, &matching[0]), "{source}");
            }
        }
        // Loop parameters and destructuring declarations are never header expressions.
        for child in loop_node.children().filter(|c| {
            matches!(
                c.kind(),
                SyntaxKind::KT_PARAM | SyntaxKind::KT_DESTRUCTURING_DECL
            )
        }) {
            assert!(!is_loop_header_expr(&loop_node, &child), "{source}");
        }
        // Non-child and non-loop parents always return false.
        assert!(!is_loop_header_expr(&root, &loop_node), "{source}");
        assert!(!is_loop_header_expr(&loop_node, &root), "{source}");
    }
}

#[test]
fn parser_recovered_loop_headers_do_not_misclassify_bodies_as_header_expressions() {
    use DiagnosticKind as D;
    use vlie_ast_kotlin::loops::is_loop_header_expr;
    use vlie_syntax::parser::{AstNode, ParseMode};

    // Missing `(` or missing `in`: parser inserts an `ERROR` placeholder and parses
    // `when {}` as the loop body — never a header expression.
    for (source, loop_kind) in [
        ("fun f() { while when {} }", SyntaxKind::KT_WHILE_STMT),
        ("fun f() { for when {} }", SyntaxKind::KT_FOR_STMT),
        ("fun f() { for (i) when {} }", SyntaxKind::KT_FOR_STMT),
        ("fun f() { while () when {} }", SyntaxKind::KT_WHILE_STMT),
        ("fun f() { for (i in ) when {} }", SyntaxKind::KT_FOR_STMT),
        ("fun f() { do when {} }", SyntaxKind::KT_DO_WHILE_STMT),
        ("fun f() { do when {} while }", SyntaxKind::KT_DO_WHILE_STMT),
    ] {
        let root = vlie_ast_kotlin::parse_kotlin(source, ParseMode::Full)
            .tree()
            .syntax()
            .clone();
        let loop_node = root
            .descendants()
            .find(|n| n.kind() == loop_kind)
            .expect("loop node");
        let when_node = loop_node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_WHEN_EXPR)
            .unwrap_or_else(|| {
                panic!("expected KT_WHEN_EXPR body child in {source}: {loop_node:#?}")
            });
        assert!(
            !is_loop_header_expr(&loop_node, &when_node),
            "{source}: body when must not be classified as header"
        );
        assert_ranges(source, D::KEmptyWhenExpression, &[]);
    }

    // Unclosed header with a recovered assignment followed by an expression body:
    // the assignment occupies the header slot (K01065), while the following `when {}`
    // is the loop body (no K22004).
    for (source, loop_kind) in [
        (
            "fun f(x: Int) { while (x = 1 when {} }",
            SyntaxKind::KT_WHILE_STMT,
        ),
        (
            "fun f(x: Int) { for (i in x = 1 when {} }",
            SyntaxKind::KT_FOR_STMT,
        ),
    ] {
        let root = vlie_ast_kotlin::parse_kotlin(source, ParseMode::Full)
            .tree()
            .syntax()
            .clone();
        let loop_node = root
            .descendants()
            .find(|n| n.kind() == loop_kind)
            .expect("loop node");
        let assign_node = loop_node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_ASSIGNMENT_STMT)
            .unwrap_or_else(|| {
                panic!("expected KT_ASSIGNMENT_STMT header child in {source}: {loop_node:#?}")
            });
        let when_node = loop_node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_WHEN_EXPR)
            .unwrap_or_else(|| {
                panic!("expected KT_WHEN_EXPR body child in {source}: {loop_node:#?}")
            });
        assert!(is_loop_header_expr(&loop_node, &assign_node), "{source}");
        assert!(!is_loop_header_expr(&loop_node, &when_node), "{source}");
        assert_ranges(source, D::KAssignmentInExpressionContext, &["x = 1"]);
        assert_ranges(source, D::KEmptyWhenExpression, &[]);
    }

    // Unclosed header where `when {}` itself IS the first child after `(` / `in`:
    // still classified as the header expression (K22004).
    for (source, loop_kind) in [
        ("fun f() { while (when {} }", SyntaxKind::KT_WHILE_STMT),
        ("fun f() { for (i in when {} }", SyntaxKind::KT_FOR_STMT),
        (
            "fun f() { do while (when {} }",
            SyntaxKind::KT_DO_WHILE_STMT,
        ),
    ] {
        let root = vlie_ast_kotlin::parse_kotlin(source, ParseMode::Full)
            .tree()
            .syntax()
            .clone();
        let loop_node = root
            .descendants()
            .find(|n| n.kind() == loop_kind)
            .expect("loop node");
        let when_node = loop_node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_WHEN_EXPR)
            .unwrap_or_else(|| {
                panic!("expected KT_WHEN_EXPR header child in {source}: {loop_node:#?}")
            });
        assert!(is_loop_header_expr(&loop_node, &when_node), "{source}");
        assert_ranges(source, D::KEmptyWhenExpression, &["when {}"]);
    }
}

#[test]
fn recovered_loops_without_delimiters_fall_back_safely() {
    use DiagnosticKind as D;
    use rowan::{GreenNodeBuilder, SyntaxKind as RawKind};

    // `while (when {}` missing R_PAREN: condition is first child -> value required.
    let mut builder = GreenNodeBuilder::new();
    builder.start_node(RawKind(SyntaxKind::KT_WHILE_STMT as u16));
    builder.token(RawKind(SyntaxKind::KT_WHILE_KW as u16), "while");
    builder.token(RawKind(SyntaxKind::L_PAREN as u16), "(");
    builder.start_node(RawKind(SyntaxKind::KT_WHEN_EXPR as u16));
    builder.token(RawKind(SyntaxKind::KT_WHEN_KW as u16), "when");
    builder.token(RawKind(SyntaxKind::L_BRACE as u16), "{");
    builder.token(RawKind(SyntaxKind::R_BRACE as u16), "}");
    builder.finish_node();
    builder.finish_node();
    let unclosed_while = SyntaxNode::new_root(builder.finish());
    assert_eq!(
        super::run_check_on_root(&unclosed_while, "KEmptyWhenExpression").len(),
        1
    );

    // `do when {}` missing `while` keyword: body is before missing `while` -> statement, not value.
    let mut builder = GreenNodeBuilder::new();
    builder.start_node(RawKind(SyntaxKind::KT_DO_WHILE_STMT as u16));
    builder.token(RawKind(SyntaxKind::KT_DO_KW as u16), "do");
    builder.start_node(RawKind(SyntaxKind::KT_WHEN_EXPR as u16));
    builder.token(RawKind(SyntaxKind::KT_WHEN_KW as u16), "when");
    builder.token(RawKind(SyntaxKind::L_BRACE as u16), "{");
    builder.token(RawKind(SyntaxKind::R_BRACE as u16), "}");
    builder.finish_node();
    builder.finish_node();
    let incomplete_do = SyntaxNode::new_root(builder.finish());
    assert!(super::run_check_on_root(&incomplete_do, "KEmptyWhenExpression").is_empty());

    // `for ((a, b) in when {}` missing R_PAREN: iterable is first non-param/destructuring child.
    let mut builder = GreenNodeBuilder::new();
    builder.start_node(RawKind(SyntaxKind::KT_FOR_STMT as u16));
    builder.token(RawKind(SyntaxKind::KT_FOR_KW as u16), "for");
    builder.token(RawKind(SyntaxKind::L_PAREN as u16), "(");
    builder.start_node(RawKind(SyntaxKind::KT_DESTRUCTURING_DECL as u16));
    builder.token(RawKind(SyntaxKind::L_PAREN as u16), "(");
    builder.token(RawKind(SyntaxKind::IDENT as u16), "a");
    builder.token(RawKind(SyntaxKind::R_PAREN as u16), ")");
    builder.finish_node();
    builder.token(RawKind(SyntaxKind::KT_IN_KW as u16), "in");
    builder.start_node(RawKind(SyntaxKind::KT_WHEN_EXPR as u16));
    builder.token(RawKind(SyntaxKind::KT_WHEN_KW as u16), "when");
    builder.token(RawKind(SyntaxKind::L_BRACE as u16), "{");
    builder.token(RawKind(SyntaxKind::R_BRACE as u16), "}");
    builder.finish_node();
    builder.finish_node();
    let unclosed_for = SyntaxNode::new_root(builder.finish());
    let diags = super::run_check_on_root(&unclosed_for, "KEmptyWhenExpression");
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, D::KEmptyWhenExpression);
}

#[test]
fn is_used_as_expression_propagates_through_labeled_and_annotated_nested_branches() {
    use DiagnosticKind as D;

    for (source, expected) in [
        ("fun f() = lbl@ when {}", &["when {}"][..]),
        ("fun f() = @Ann lbl@ when {}", &["when {}"]),
        ("fun f() = if (true) lbl@ when {} else 1", &["when {}"]),
        (
            "fun f() = when (x) { else -> { lbl@ when {} } }",
            &["when {}"],
        ),
        ("fun f() { lbl@ when {} }", &[]),
        ("fun f() { if (true) { when {} } else { 1 } }", &[]),
        // An if without else never supplies a value to its then-branch.
        ("fun f() = if (true) when {}", &[]),
        ("fun f() { val x = if (true) { when {} } }", &[]),
    ] {
        assert_ranges(source, D::KEmptyWhenExpression, expected);
    }
}
