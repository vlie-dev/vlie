// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Typed AST wrappers for Java CST nodes.

pub mod generated;
pub mod make;

pub use generated::*;

use vlie_common::SyntaxKind;

use crate::parser::{AstNode, SyntaxNode, SyntaxToken};

/// Every annotation written as a modifier of the declaration `decl`: the
/// annotations in its modifier list and, for a method, the ones between its
/// type parameters and its result (JLS 8.4), in source order.
pub fn modifier_annotations(decl: &SyntaxNode) -> impl Iterator<Item = Annotation> + use<> {
    let listed = decl
        .children()
        .filter(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
        .flat_map(|list| list.children().filter_map(Annotation::cast));
    let after_type_params = MethodDecl::cast(decl.clone())
        .into_iter()
        .flat_map(|method| method.annotations_after_type_params());
    listed.chain(after_type_params)
}

impl Annotation {
    /// The declaration this annotation is written as a modifier of: the owner
    /// of the modifier list that holds it, or the method whose type
    /// parameters it follows. `None` for an annotation anywhere else, such as
    /// in a type or as an element value, for one a package, type parameter or
    /// record component holds as a direct child, and for one that ends a file
    /// with no declaration after it, which modifies nothing.
    pub fn modified_declaration(&self) -> Option<SyntaxNode> {
        let parent = self.syntax().parent()?;
        if parent.kind() == SyntaxKind::MODIFIER_LIST {
            return parent
                .parent()
                .filter(|n| !matches!(n.kind(), SyntaxKind::SOURCE_FILE | SyntaxKind::ERROR));
        }
        parent
            .ancestors()
            .skip(1)
            .find(|n| n.kind() != SyntaxKind::ARRAY_TYPE)
            .and_then(MethodDecl::cast)
            .filter(|method| {
                method
                    .annotations_after_type_params()
                    .any(|a| a.syntax() == self.syntax())
            })
            .map(|method| method.syntax().clone())
    }

    /// The declaration this annotation annotates: the one it modifies
    /// ([`Self::modified_declaration`]), or the package, type parameter or
    /// record component that holds it. `None` when it stands in a type
    /// position, is another annotation's element value or annotates nothing.
    ///
    /// The tree keeps a declaration's annotations in its modifier list, a
    /// pattern's and a lambda parameter's included, except that a package,
    /// type parameter and record component take them as direct children.
    /// There only an annotation ahead of every other child node modifies the
    /// declaration: one after the declared type, as in `int @A ... values`,
    /// annotates the type.
    pub fn annotated_declaration(&self) -> Option<SyntaxNode> {
        if let Some(decl) = self.modified_declaration() {
            return Some(decl);
        }
        let parent = self.syntax().parent()?;
        let holds_annotations = matches!(
            parent.kind(),
            SyntaxKind::PACKAGE_DECL | SyntaxKind::TYPE_PARAM | SyntaxKind::RECORD_COMPONENT
        );
        (holds_annotations
            && std::iter::successors(self.syntax().prev_sibling(), |n| n.prev_sibling())
                .all(|n| n.kind() == SyntaxKind::ANNOTATION))
        .then_some(parent)
    }
}

impl RecordDecl {
    /// The components the record's own header declares, in order. A record
    /// declared in this record's body has components of its own, which these
    /// are not.
    pub fn components(&self) -> impl Iterator<Item = SyntaxNode> + use<> {
        self.param_list().into_iter().flat_map(|list| {
            list.syntax()
                .children()
                .filter(|c| c.kind() == SyntaxKind::RECORD_COMPONENT)
                .collect::<Vec<_>>()
        })
    }
}

impl MethodDecl {
    /// The annotations written between the method's type parameters and its
    /// result, as in `<T> @A String m()` (JLS 8.4).
    ///
    /// The tree keeps them at the head of the result's type node, where they
    /// may annotate the type, as `@A String` does, or stand before `void`,
    /// which no annotation can annotate. Either way they modify the method
    /// declaration too, just as an annotation among its modifiers does
    /// (JLS 9.7.4), so [`modifier_annotations`] reads them with the ones in
    /// the method's modifier list.
    pub fn annotations_after_type_params(&self) -> impl Iterator<Item = Annotation> + use<> {
        let mut head = self.type_();
        // `<T> @A String[] m()` annotates the element type of the array.
        while let Some(Type::ArrayType(array)) = head {
            head = array.element_type();
        }
        let head = head.filter(|_| self.type_param_list().is_some());
        head.into_iter().flat_map(|ty| {
            ty.syntax()
                .children()
                .take_while(|c| c.kind() == SyntaxKind::ANNOTATION)
                .filter_map(Annotation::cast)
        })
    }

    /// Whether the method's result is `void`, written bare as in `void m()`
    /// or after annotations as in `<T> @A void m()`, where the tree wraps the
    /// keyword in a `PrimitiveType` with the annotations.
    pub fn returns_void(&self) -> bool {
        match self.type_() {
            None => true,
            Some(Type::PrimitiveType(primitive)) => primitive.void_token().is_some(),
            Some(_) => false,
        }
    }
}

impl ImportModuleDecl {
    /// The contextual `module` keyword token of an `import module M;`
    /// declaration (JEP 511), lexed as an `IDENT` directly under the node.
    pub fn module_token(&self) -> Option<SyntaxToken> {
        self.syntax()
            .children_with_tokens()
            .filter_map(|e| e.into_token())
            .find(|t| t.kind() == SyntaxKind::IDENT && t.text() == "module")
    }
}

impl CallExpr {
    /// The `this` or `super` keyword when this call is an explicit constructor
    /// invocation (JLS 8.8.7.1): `this(...)`, `super(...)`, `Primary.super(...)`,
    /// or one of them with explicit type arguments, `<T>this(...)` or
    /// `Primary.<T>super(...)`.
    ///
    /// A method call through `this` or `super` with explicit type arguments,
    /// `this.<T>m()`, also starts with the keyword, but continues with `.`, the
    /// type arguments and the method's name, so a call that names a method is
    /// never a constructor invocation.
    pub fn constructor_invocation_keyword(&self) -> Option<SyntaxToken> {
        let keyword_in = |node: &SyntaxNode| {
            node.children_with_tokens()
                .filter_map(|element| element.into_token())
                .find(|token| matches!(token.kind(), SyntaxKind::THIS_KW | SyntaxKind::SUPER_KW))
        };
        // After type arguments the keyword stands in the call itself, where a
        // method call has its name.
        if let Some(keyword) = keyword_in(self.syntax()) {
            return Some(keyword);
        }
        let names_method = self.syntax().children_with_tokens().any(|element| {
            matches!(
                element.kind(),
                SyntaxKind::DOT | SyntaxKind::NAME_REF | SyntaxKind::NAME_EXPR
            )
        });
        self.syntax()
            .children()
            .find(|callee| {
                matches!(
                    callee.kind(),
                    SyntaxKind::THIS_EXPR | SyntaxKind::SUPER_EXPR
                )
            })
            .filter(|_| !names_method)
            .and_then(|callee| keyword_in(&callee))
    }
}

impl ExprStmt {
    /// The call this statement consists of when it is an explicit constructor
    /// invocation statement (JLS 8.8.7.1), such as `this(1);` or
    /// `outer.super();`.
    pub fn constructor_invocation(&self) -> Option<CallExpr> {
        self.syntax()
            .children()
            .find_map(CallExpr::cast)
            .filter(|call| call.constructor_invocation_keyword().is_some())
    }
}

impl Block {
    /// The explicit constructor invocation statement of this block read as a
    /// constructor body: the first of its own statements that is one
    /// (JLS 8.8.7). Statements before it are the constructor's prologue,
    /// which Java 25 allows, and an invocation nested in another statement is
    /// not the body's, because one stands only as a statement of the body.
    pub fn explicit_constructor_invocation(&self) -> Option<ExprStmt> {
        self.syntax()
            .children()
            .filter_map(ExprStmt::cast)
            .find(|stmt| stmt.constructor_invocation().is_some())
    }
}

#[cfg(test)]
mod tests {
    //! Tests for Java AST typed node wrappers.

    use rowan::GreenNodeBuilder;
    use vlie_common::SyntaxKind;

    use crate::ast::java::*;
    use crate::parser::{AstNode, SyntaxNode};

    /// Build a minimal green tree with a single node of the given kind.
    fn make_node(kind: SyntaxKind) -> SyntaxNode {
        let mut builder = GreenNodeBuilder::new();
        builder.start_node(rowan::SyntaxKind(kind as u16));
        builder.finish_node();
        SyntaxNode::new_root(builder.finish())
    }

    #[test]
    fn cast_class_decl() {
        let node = make_node(SyntaxKind::CLASS_DECL);
        assert!(ClassDecl::can_cast(SyntaxKind::CLASS_DECL));
        let typed = ClassDecl::cast(node);
        assert!(typed.is_some());
        assert_eq!(typed.unwrap().syntax().kind(), SyntaxKind::CLASS_DECL);
    }

    #[test]
    fn cast_wrong_kind_fails() {
        let node = make_node(SyntaxKind::METHOD_DECL);
        assert!(ClassDecl::cast(node).is_none());
    }

    #[test]
    fn cast_enum_type() {
        // Item is an alternation; ClassDecl should cast to Item
        let node = make_node(SyntaxKind::CLASS_DECL);
        assert!(Item::can_cast(SyntaxKind::CLASS_DECL));
        let item = Item::cast(node);
        assert!(item.is_some());
        assert!(matches!(item.unwrap(), Item::ClassDecl(_)));
    }

    #[test]
    fn cast_expr_enum() {
        let node = make_node(SyntaxKind::BINARY_EXPR);
        assert!(Expr::can_cast(SyntaxKind::BINARY_EXPR));
        let expr = Expr::cast(node);
        assert!(matches!(expr, Some(Expr::BinaryExpr(_))));
    }

    #[test]
    fn cast_type_enum() {
        let node = make_node(SyntaxKind::PRIMITIVE_TYPE);
        assert!(Type::can_cast(SyntaxKind::PRIMITIVE_TYPE));
        let ty = Type::cast(node);
        assert!(matches!(ty, Some(Type::PrimitiveType(_))));
    }

    #[test]
    fn type_arg_wraps_arg_node() {
        // TYPE_ARG is a real wrapper node the parser produces (it has its own
        // SyntaxKind), so TypeArg is a struct that casts the TYPE_ARG kind — not the
        // inner Type / WildcardType, which are its children.
        let node = make_node(SyntaxKind::TYPE_ARG);
        assert!(TypeArg::can_cast(SyntaxKind::TYPE_ARG));
        assert!(TypeArg::cast(node).is_some());
        assert!(!TypeArg::can_cast(SyntaxKind::WILDCARD_TYPE));
    }

    #[test]
    fn stmt_enum_variants() {
        let node = make_node(SyntaxKind::IF_STMT);
        assert!(Stmt::can_cast(SyntaxKind::IF_STMT));
        assert!(matches!(Stmt::cast(node), Some(Stmt::IfStmt(_))));
    }

    #[test]
    fn accessors_navigate_real_tree() {
        use crate::parser::{ParseMode, parse_java};

        let parse = parse_java("class Foo { int x; }", ParseMode::Full);
        let file: SourceFile = parse.tree();

        // Repetition accessor: SourceFile.items() -> AstChildren<Item>.
        let Item::ClassDecl(class) = file.items().next().expect("one item") else {
            panic!("expected a class declaration");
        };
        // Singular accessor reaching the NAME node, then its identifier text
        // (the node carries leading trivia, so trim before comparing).
        assert_eq!(
            class.name().unwrap().syntax().text().to_string().trim(),
            "Foo"
        );
        // Nested repetition: the class body's members.
        assert!(class.class_body().is_some());
    }

    #[test]
    fn annotated_declaration_is_what_holds_the_annotation() {
        use crate::parser::{ParseMode, parse_java};

        let annotated = |source: &str| -> Vec<Option<SyntaxKind>> {
            parse_java(source, ParseMode::Full)
                .tree()
                .syntax()
                .descendants()
                .filter_map(Annotation::cast)
                .map(|a| a.annotated_declaration().map(|decl| decl.kind()))
                .collect()
        };
        assert_eq!(
            annotated(
                "@A package p;\n\
                 @A record R<@A T>(@A int c, int @A ... d) { <U> @A U m(@A int p) { return null; } }"
            ),
            [
                Some(SyntaxKind::PACKAGE_DECL),
                Some(SyntaxKind::RECORD_DECL),
                Some(SyntaxKind::TYPE_PARAM),
                Some(SyntaxKind::RECORD_COMPONENT),
                None,
                Some(SyntaxKind::METHOD_DECL),
                Some(SyntaxKind::PARAM),
            ]
        );
        assert_eq!(annotated("@A module m {}"), [Some(SyntaxKind::MODULE_DECL)]);
        // Annotations with no declaration after them annotate nothing.
        assert_eq!(annotated("@A @B"), [None, None]);
        assert_eq!(annotated("class C {} @A"), [None]);
    }

    #[test]
    fn positional_nth_accessors_pick_operands() {
        use crate::parser::{ParseMode, parse_java};

        let parse = parse_java("class T { boolean f() { return 1 < 2; } }", ParseMode::Full);
        let bin = parse
            .tree()
            .syntax()
            .descendants()
            .find_map(BinaryExpr::cast)
            .expect("a binary expression");
        // lhs()/rhs() are positional nth(0)/nth(1) over Expr children.
        assert_eq!(bin.lhs().unwrap().syntax().text().to_string().trim(), "1");
        assert_eq!(bin.rhs().unwrap().syntax().text().to_string().trim(), "2");
    }

    #[test]
    fn closing_brace_token_accessor_resolves() {
        use crate::parser::{ParseMode, parse_java};

        // Regression: the `}` token-accessor must resolve to R_BRACE. A doc-comment
        // parsing bug once bound `}` to TEMPLATE_ENTRY_END, so `r_brace_token()` was
        // never generated and the brace was unreachable.
        let parse = parse_java("class Foo { }", ParseMode::Full);
        let body = parse
            .tree()
            .syntax()
            .descendants()
            .find_map(ClassBody::cast)
            .expect("a class body");
        assert!(body.l_brace_token().is_some(), "{{ reachable");
        assert_eq!(body.r_brace_token().unwrap().text(), "}");
    }

    /// The invocation of each constructor body in `source`, as its text.
    fn invocations(source: &str) -> Vec<Option<String>> {
        use crate::parser::{ParseMode, parse_java};

        let parse = parse_java(source, ParseMode::Full);
        parse
            .tree()
            .syntax()
            .descendants()
            .filter_map(ConstructorDecl::cast)
            .map(|ctor| {
                ctor.body()
                    .and_then(|b| b.explicit_constructor_invocation())
                    .map(|s| s.syntax().text().to_string().trim().to_string())
            })
            .collect()
    }

    #[test]
    fn explicit_constructor_invocation_follows_a_prologue() {
        let found = invocations(
            "class D { D(int a) { if (a < 0) throw new E(); int b = a; this(); } \
             D() { super(); } D(long l) { this.m(); } D(char c) { if (c > 0) { this(); } } }",
        );
        assert_eq!(
            found,
            [
                Some("this();".to_string()),
                Some("super();".to_string()),
                None,
                None
            ]
        );
    }

    #[test]
    fn a_constructor_invocation_takes_a_qualifier_and_type_arguments() {
        for (call, keyword) in [
            ("this(1);", Some("this")),
            ("<T>this(1);", Some("this")),
            ("super(1);", Some("super")),
            ("<T>super(1);", Some("super")),
            ("outer.super(1);", Some("super")),
            ("outer.<T>super(1);", Some("super")),
            ("a.b.<T>super(1);", Some("super")),
            ("make().<T>super(1);", Some("super")),
            ("this.<T>super(1);", Some("super")),
            ("this.<T>m(1);", None),
            ("super.<T>m(1);", None),
            ("super.m(1);", None),
            ("outer.<T>m(1);", None),
            ("m(this);", None),
        ] {
            let parse = crate::parser::parse_java(
                &format!("class D {{ D() {{ {call} }} }}"),
                crate::parser::ParseMode::Full,
            );
            let body = parse
                .tree()
                .syntax()
                .descendants()
                .find_map(Block::cast)
                .unwrap();
            let found = body
                .explicit_constructor_invocation()
                .and_then(|statement| statement.constructor_invocation())
                .and_then(|call| call.constructor_invocation_keyword());
            assert_eq!(found.as_ref().map(|token| token.text()), keyword, "{call}");
        }
    }

    #[test]
    fn import_module_decl_accessors() {
        use crate::parser::{ParseMode, parse_java};

        let parse = parse_java(
            "import java.util.List;\nimport module java.base;\nimport module com.acme.api;\nclass C {}",
            ParseMode::Full,
        );
        let file: SourceFile = parse.tree();
        assert_eq!(file.import_decls().count(), 1);
        let module_imports: Vec<ImportModuleDecl> = file.import_module_decls().collect();
        assert_eq!(module_imports.len(), 2);

        let first = &module_imports[0];
        assert_eq!(first.import_token().unwrap().text(), "import");
        assert_eq!(first.module_token().unwrap().text(), "module");
        assert_eq!(first.semicolon_token().unwrap().text(), ";");
        let names: Vec<String> = first
            .name_refs()
            .map(|r| r.syntax().text().to_string().trim().to_string())
            .collect();
        assert_eq!(names, ["java", "base"]);

        let second_names: Vec<String> = module_imports[1]
            .name_refs()
            .map(|r| r.syntax().text().to_string().trim().to_string())
            .collect();
        assert_eq!(second_names, ["com", "acme", "api"]);
    }

    #[test]
    fn cast_source_file() {
        let node = make_node(SyntaxKind::SOURCE_FILE);
        assert!(SourceFile::can_cast(SyntaxKind::SOURCE_FILE));
        assert!(!SourceFile::can_cast(SyntaxKind::CLASS_DECL));
        let file = SourceFile::cast(node).expect("SOURCE_FILE casts to SourceFile");
        assert_eq!(file.syntax().kind(), SyntaxKind::SOURCE_FILE);
        assert!(SourceFile::cast(make_node(SyntaxKind::CLASS_DECL)).is_none());
    }

    #[test]
    fn java_parse_entry_points_return_source_file() {
        use crate::parser::{
            ParseMode, parse_java, parse_java_at, parse_java_expr, parse_java_module,
            parse_java_type, parse_java_type_params,
        };

        let unit: SourceFile = parse_java("package p; class C {}", ParseMode::Full).tree();
        assert_eq!(unit.syntax().kind(), SyntaxKind::SOURCE_FILE);
        assert!(unit.package_decl().is_some());
        assert_eq!(unit.items().count(), 1);

        let at_unit: SourceFile = parse_java_at("src/C.java", "class C {}", ParseMode::Full).tree();
        assert_eq!(at_unit.items().count(), 1);

        let at_module: SourceFile =
            parse_java_at("src/module-info.java", "module m {}", ParseMode::Diet).tree();
        assert!(
            at_module
                .syntax()
                .children()
                .any(|c| c.kind() == SyntaxKind::MODULE_DECL)
        );

        let module: SourceFile = parse_java_module("module m {}").tree();
        assert!(
            module
                .syntax()
                .children()
                .any(|c| c.kind() == SyntaxKind::MODULE_DECL)
        );

        let ty: SourceFile = parse_java_type("List<String>").tree();
        assert_eq!(ty.syntax().kind(), SyntaxKind::SOURCE_FILE);
        assert!(ty.syntax().children().any(|c| Type::can_cast(c.kind())));

        let tparams: SourceFile = parse_java_type_params("<T extends Foo>").tree();
        assert_eq!(tparams.syntax().kind(), SyntaxKind::SOURCE_FILE);
        assert!(
            tparams
                .syntax()
                .children()
                .any(|c| TypeParamList::can_cast(c.kind()))
        );

        let expr: SourceFile = parse_java_expr("1 + 2").tree();
        assert_eq!(expr.syntax().kind(), SyntaxKind::SOURCE_FILE);
        assert!(expr.syntax().children().any(|c| Expr::can_cast(c.kind())));
    }
}
