// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Typed AST wrappers for Kotlin CST nodes.

pub mod generated;
pub mod labels;
pub mod make;

pub use generated::*;

#[cfg(test)]
mod tests {
    //! Tests for Kotlin AST typed node wrappers (parity with the Java set).

    use rowan::GreenNodeBuilder;
    use vlie_common::SyntaxKind;

    use crate::ast::kotlin::*;
    use crate::parser::{AstNode, SyntaxNode};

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
        use crate::parser::{ParseMode, parse_kotlin};

        let parse = parse_kotlin("class Foo { val x = 1 }", ParseMode::Full);
        let file = KtSourceFile::cast(parse.tree().syntax().clone()).unwrap();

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
        use crate::parser::{ParseMode, parse_kotlin};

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
}
