// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_common::SyntaxKind;
use vlie_parser::{AstNode, ParseMode, parse_java};

#[test]
fn java_type_argument_continuations() {
    // javac 25 accepts the calls, references, and shifts. It accepts the
    // comparison chain's syntax and rejects attribution of boolean > int.
    for (expression, kind, type_args) in [
        ("this.<Box<String>>value()", SyntaxKind::CALL_EXPR, 2),
        ("this.<Box<Box<String>>>value()", SyntaxKind::CALL_EXPR, 3),
        ("Box<Box<String>>::new", SyntaxKind::METHOD_REF_EXPR, 2),
        ("Box<Box<Box<String>>>::new", SyntaxKind::METHOD_REF_EXPR, 3),
        ("Box<?>[]::new", SyntaxKind::METHOD_REF_EXPR, 1),
        // javac --release 9 accepts a class named `var` and its constructor reference.
        ("var<String>::new", SyntaxKind::METHOD_REF_EXPR, 1),
        (
            "Box<String>.Inner<Integer>::get",
            SyntaxKind::METHOD_REF_EXPR,
            2,
        ),
        ("a < b > c", SyntaxKind::BINARY_EXPR, 0),
        ("a < b >> c[0]", SyntaxKind::BINARY_EXPR, 0),
        ("a < b >>> c[0]", SyntaxKind::BINARY_EXPR, 0),
    ] {
        let source = format!("class C {{ Object value = {expression}; }}");
        let parse = parse_java(&source, ParseMode::Full);
        assert!(
            parse.errors().is_empty(),
            "{expression}: {:?}",
            parse.errors()
        );
        let tree = parse.tree();
        let root = tree.syntax();
        assert_eq!(root.text().to_string(), source);
        let expr = root
            .descendants()
            .find(|node| node.kind() == kind)
            .expect(expression);
        assert_eq!(expr.text().to_string().trim(), expression);
        if kind == SyntaxKind::METHOD_REF_EXPR {
            let qualifier = expr
                .first_child()
                .and_then(|receiver| receiver.first_child());
            assert!(
                qualifier.is_some_and(|node| matches!(
                    node.kind(),
                    SyntaxKind::CLASS_TYPE | SyntaxKind::ARRAY_TYPE
                )),
                "{expression}"
            );
        }
        assert_eq!(
            expr.descendants()
                .filter(|node| node.kind() == SyntaxKind::TYPE_ARG_LIST)
                .count(),
            type_args,
            "{expression}"
        );
    }
}
