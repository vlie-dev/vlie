// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Typed AST wrappers for Kotlin CST nodes.

#[cfg(test)]
use vlie_test_support as _;

pub mod generated;
pub mod labels;
pub mod make;

pub use generated::*;

use vlie_syntax::parser::{Parse, ParseMode};

/// Parse a Kotlin source file into a typed [`Parse<KtSourceFile>`].
pub fn parse_kotlin(source: &str, mode: ParseMode) -> Parse<KtSourceFile> {
    vlie_parser_kotlin::parse_kotlin_as(source, mode)
}

/// Parse a Kotlin script (`.kts`) into a typed [`Parse<KtSourceFile>`].
pub fn parse_kotlin_script(source: &str, mode: ParseMode) -> Parse<KtSourceFile> {
    vlie_parser_kotlin::parse_kotlin_script_as(source, mode)
}

/// Parse a Kotlin type reference into a typed [`Parse<KtSourceFile>`].
pub fn parse_kotlin_type(source: &str) -> Parse<KtSourceFile> {
    vlie_parser_kotlin::parse_kotlin_type_as(source)
}

/// Parse a Kotlin expression into a typed [`Parse<KtSourceFile>`].
pub fn parse_kotlin_expr(source: &str) -> Parse<KtSourceFile> {
    vlie_parser_kotlin::parse_kotlin_expr_as(source)
}

#[cfg(test)]
mod tests {
    //! Tests for Kotlin AST typed node wrappers (parity with the Java set).

    use rowan::GreenNodeBuilder;
    use vlie_syntax_kind::SyntaxKind;

    use crate::*;
    use vlie_syntax::parser::{AstNode, SyntaxNode};

    /// Build a minimal green tree with a single node of the given kind.
    fn make_node(kind: SyntaxKind) -> SyntaxNode {
        let mut builder = GreenNodeBuilder::new();
        builder.start_node(rowan::SyntaxKind(kind as u16));
        builder.finish_node();
        SyntaxNode::new_root(builder.finish())
    }

    #[test]
    fn cast_kt_class_decl() {
        let node = make_node(SyntaxKind::KT_CLASS_DECL);
        assert!(KtClassDecl::can_cast(SyntaxKind::KT_CLASS_DECL));
        let typed = KtClassDecl::cast(node);
        assert_eq!(typed.unwrap().syntax().kind(), SyntaxKind::KT_CLASS_DECL);
    }

    #[test]
    fn cast_wrong_kind_fails() {
        let node = make_node(SyntaxKind::KT_FUN_DECL);
        assert!(KtClassDecl::cast(node).is_none());
    }

    #[test]
    fn cast_declaration_enum() {
        // KtDeclaration is an alternation; KtClassDecl casts to it.
        let node = make_node(SyntaxKind::KT_CLASS_DECL);
        assert!(KtDeclaration::can_cast(SyntaxKind::KT_CLASS_DECL));
        assert!(matches!(
            KtDeclaration::cast(node),
            Some(KtDeclaration::KtClassDecl(_))
        ));
    }

    #[test]
    fn accessors_navigate_real_tree() {
        use vlie_syntax::parser::ParseMode;
        use crate::parse_kotlin;

        let parse = parse_kotlin("class Foo { val x = 1 }", ParseMode::Full);
        let file: KtSourceFile = parse.tree();

        // HasDeclarations::declarations() -> AstChildren<KtDeclaration>.
        let KtDeclaration::KtClassDecl(class) =
            file.declarations().next().expect("one declaration")
        else {
            panic!("expected a class declaration");
        };
        // Method name dropped the `kt_` prefix: it is `name()`, not `kt_name()`.
        assert_eq!(
            class.name().unwrap().syntax().text().to_string().trim(),
            "Foo"
        );
        assert!(class.class_body().is_some());
    }

    #[test]
    fn property_keyword_token_accessor_resolves() {
        use vlie_syntax::parser::ParseMode;
        use crate::parse_kotlin;

        // `val`/`var` keyword token accessors on KtPropertyDecl.
        let parse = parse_kotlin("val x = 1", ParseMode::Full);
        let prop = parse
            .tree()
            .syntax()
            .descendants()
            .find_map(KtPropertyDecl::cast)
            .expect("a property");
        assert!(prop.val_token().is_some());
        assert!(prop.var_token().is_none());
    }

    #[test]
    fn cast_kt_source_file() {
        let node = make_node(SyntaxKind::KT_SOURCE_FILE);
        assert!(KtSourceFile::can_cast(SyntaxKind::KT_SOURCE_FILE));
        assert!(!KtSourceFile::can_cast(SyntaxKind::KT_CLASS_DECL));
        let file = KtSourceFile::cast(node).expect("KT_SOURCE_FILE casts to KtSourceFile");
        assert_eq!(file.syntax().kind(), SyntaxKind::KT_SOURCE_FILE);
        assert!(KtSourceFile::cast(make_node(SyntaxKind::KT_CLASS_DECL)).is_none());
    }

    #[test]
    fn kotlin_parse_entry_points_return_kt_source_file() {
        use vlie_syntax::parser::ParseMode;
        use crate::{
            parse_kotlin, parse_kotlin_expr, parse_kotlin_script, parse_kotlin_type,
        };

        let unit: KtSourceFile = parse_kotlin("package p\nclass C", ParseMode::Full).tree();
        assert_eq!(unit.syntax().kind(), SyntaxKind::KT_SOURCE_FILE);
        assert!(unit.package_directive().is_some());
        assert_eq!(unit.declarations().count(), 1);

        let script: KtSourceFile = parse_kotlin_script("val x = 1\nx + 2", ParseMode::Full).tree();
        assert_eq!(script.syntax().kind(), SyntaxKind::KT_SOURCE_FILE);
        assert_eq!(script.declarations().count(), 1);

        let ty: KtSourceFile = parse_kotlin_type("List<String>?").tree();
        assert_eq!(ty.syntax().kind(), SyntaxKind::KT_SOURCE_FILE);
        assert!(ty.syntax().children().any(|c| KtType::can_cast(c.kind())));

        let expr: KtSourceFile = parse_kotlin_expr("1 + 2").tree();
        assert_eq!(expr.syntax().kind(), SyntaxKind::KT_SOURCE_FILE);
        assert!(expr.syntax().children().any(|c| KtExpr::can_cast(c.kind())));
    }

    #[test]
    fn property_decl_type_params_constraints_destructuring_and_initializer() {
        use vlie_syntax::parser::ParseMode;
        use crate::parse_kotlin;

        // Generic extension property with type parameters and a `where` constraint list.
        let ext_parse = parse_kotlin(
            "val <T> List<T>.firstItem: T where T : Any get() = this[0]",
            ParseMode::Full,
        );
        assert!(ext_parse.ok(), "errors: {:?}", ext_parse.errors());
        let KtDeclaration::KtPropertyDecl(ext_prop) = ext_parse
            .tree()
            .declarations()
            .next()
            .expect("extension property")
        else {
            panic!("expected KtPropertyDecl");
        };
        let tparams = ext_prop.type_param_list().expect("type_param_list");
        assert_eq!(tparams.syntax().text().to_string().trim(), "<T>");
        let constraints = ext_prop
            .type_constraint_list()
            .expect("type_constraint_list");
        assert_eq!(constraints.syntax().text().to_string().trim(), "T : Any");
        assert!(ext_prop.destructuring_decl().is_none());
        assert!(ext_prop.expr().is_none());

        // Plain property with an initializer expression.
        let init_parse = parse_kotlin("val count: Int = 1 + 2", ParseMode::Full);
        assert!(init_parse.ok(), "errors: {:?}", init_parse.errors());
        let KtDeclaration::KtPropertyDecl(init_prop) = init_parse
            .tree()
            .declarations()
            .next()
            .expect("initialized property")
        else {
            panic!("expected KtPropertyDecl");
        };
        let init_expr = init_prop.expr().expect("initializer expr");
        assert_eq!(init_expr.syntax().text().to_string().trim(), "1 + 2");
        assert!(init_prop.type_param_list().is_none());
        assert!(init_prop.type_constraint_list().is_none());
        assert!(init_prop.destructuring_decl().is_none());

        // Destructuring property declaration (short form inside a function body).
        let destruct_parse = parse_kotlin("fun f() { val (a, b) = pair }", ParseMode::Full);
        assert!(destruct_parse.ok(), "errors: {:?}", destruct_parse.errors());
        let destruct_prop = destruct_parse
            .tree()
            .syntax()
            .descendants()
            .find_map(KtPropertyDecl::cast)
            .expect("destructuring property");
        let destruct = destruct_prop
            .destructuring_decl()
            .expect("destructuring_decl");
        assert_eq!(destruct.syntax().text().to_string().trim(), "(a, b)");
        let destruct_init = destruct_prop.expr().expect("destructuring initializer");
        assert_eq!(destruct_init.syntax().text().to_string().trim(), "pair");
        assert!(destruct_prop.name().is_none());

        // Sibling: full-form name-based destructuring property declaration.
        let full_destruct_parse = parse_kotlin(
            "fun f() { (val a = first, var b: Int) = pair }",
            ParseMode::Full,
        );
        assert!(
            full_destruct_parse.ok(),
            "errors: {:?}",
            full_destruct_parse.errors()
        );
        let full_destruct_prop = full_destruct_parse
            .tree()
            .syntax()
            .descendants()
            .find_map(KtPropertyDecl::cast)
            .expect("full-form destructuring property");
        assert!(full_destruct_prop.destructuring_decl().is_some());
        assert_eq!(
            full_destruct_prop
                .expr()
                .expect("full-form destructuring initializer")
                .syntax()
                .text()
                .to_string()
                .trim(),
            "pair"
        );
    }
}
