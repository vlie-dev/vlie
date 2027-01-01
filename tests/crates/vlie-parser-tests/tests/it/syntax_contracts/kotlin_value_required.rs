// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_syntax::SyntaxNode;
    use vlie_syntax_check_kotlin::is_value_required;
    use vlie_syntax_kind::SyntaxKind;

    #[test]
    fn is_value_required_walks_nested_annotated_exprs_iteratively() {
        let stmt_source = "fun f(x: Boolean) { @A @B if (x) 1 }";
        let stmt_parsed = vlie_ast_kotlin::parse_kotlin(stmt_source, vlie_syntax::ParseMode::Full);
        let stmt_root = SyntaxNode::new_root(stmt_parsed.green().clone());
        let stmt_if = stmt_root
            .descendants()
            .find(|n| n.kind() == SyntaxKind::KT_IF_EXPR)
            .expect("if expression in statement position");
        let stmt_parent = stmt_if.parent().expect("parent");
        assert_eq!(stmt_parent.kind(), SyntaxKind::KT_ANNOTATED_EXPR);
        assert!(
            !is_value_required(&stmt_if, &stmt_parent),
            "annotated if in block statement position does not require a value"
        );

        let val_source = "fun f(x: Boolean) { val y = @A @B if (x) 1 }";
        let val_parsed = vlie_ast_kotlin::parse_kotlin(val_source, vlie_syntax::ParseMode::Full);
        let val_root = SyntaxNode::new_root(val_parsed.green().clone());
        let val_if = val_root
            .descendants()
            .find(|n| n.kind() == SyntaxKind::KT_IF_EXPR)
            .expect("if expression in value position");
        let val_parent = val_if.parent().expect("parent");
        assert_eq!(val_parent.kind(), SyntaxKind::KT_ANNOTATED_EXPR);
        assert!(
            is_value_required(&val_if, &val_parent),
            "annotated if in initializer value position requires a value"
        );
    }
}
