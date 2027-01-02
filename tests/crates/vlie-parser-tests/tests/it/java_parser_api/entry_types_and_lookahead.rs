// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public API tests for `vlie-parser-java` entry points, operator binding
//! powers, type parsing, and lookahead disambiguation.

use vlie_ast_java::{Expr, HasName, Item, ModuleDecl, SourceFile, Type, TypeParamList};
use vlie_diagnostics::DiagnosticKind;
use vlie_lexing::lexer::{self, Lexed};
use vlie_parser_java::expressions::{PREFIX_BP, infix_binding_power};
use vlie_parser_java::lookahead::angles::parameterized_type_operand_at;
use vlie_parser_java::{
    parse_body, parse_java_as, parse_java_at_as, parse_java_at_lexed_raw, parse_java_at_raw,
    parse_java_expr_as, parse_java_module_as, parse_java_raw, parse_java_type_as,
    parse_java_type_params_as, parse_java_type_raw,
};
use vlie_syntax::parser::core::Parser;
use vlie_syntax::parser::token_source::TokenSource;
use vlie_syntax::parser::tree_sink::TreeSink;
use vlie_syntax::parser::{AstNode, Entry, JAVA_FILE_KIND, ParseMode, SyntaxNode, run_raw};
use vlie_syntax_kind::SyntaxKind;

fn count_kind(node: &SyntaxNode, kind: SyntaxKind) -> usize {
    node.descendants().filter(|n| n.kind() == kind).count()
}

fn first_kind(node: &SyntaxNode, kind: SyntaxKind) -> Option<SyntaxNode> {
    node.descendants().find(|n| n.kind() == kind)
}

fn error_kinds(errors: &[vlie_syntax::parser::Diagnostic]) -> Vec<DiagnosticKind> {
    errors.iter().map(|d| d.kind).collect()
}

fn trimmed(node: &SyntaxNode) -> String {
    node.text().to_string().trim().to_owned()
}

fn parse_expr_root(source: &str) -> SyntaxNode {
    let parse = parse_java_expr_as::<SourceFile>(source);
    assert!(
        parse.ok(),
        "expected no errors for expression `{source}`, got: {:?}",
        error_kinds(parse.errors())
    );
    let root = parse.tree().syntax().clone();
    assert_eq!(root.text().to_string(), source);
    root.first_child()
        .expect("expression parse produces a root expression child")
}

fn parse_stmt_in_method(stmt: &str) -> (SyntaxNode, Vec<DiagnosticKind>) {
    let source = format!("class C {{ void f() {{ {stmt} }} }}");
    let raw = parse_java_raw(&source, ParseMode::Full);
    let cst = raw.cst();
    assert_eq!(cst.text().to_string(), source);
    let block = first_kind(&cst, SyntaxKind::BLOCK).expect("method body block");
    let stmt_node = block
        .first_child()
        .expect("statement inside method body block");
    (stmt_node, error_kinds(&raw.errors))
}

#[test]
fn raw_entry_points_dispatch_files_modules_and_modes() {
    let class_src = "package p;\nclass C { int f() { return 1; } }\n";
    let full = parse_java_raw(class_src, ParseMode::Full);
    let diet = parse_java_raw(class_src, ParseMode::Diet);
    assert!(full.errors.is_empty());
    assert!(diet.errors.is_empty());
    assert_eq!(full.cst().text().to_string(), class_src);
    assert_eq!(diet.cst().text().to_string(), class_src);
    assert_eq!(count_kind(&full.cst(), SyntaxKind::BLOCK), 1);
    assert_eq!(count_kind(&full.cst(), SyntaxKind::BLOCK_STUB), 0);
    assert_eq!(count_kind(&full.cst(), SyntaxKind::RETURN_STMT), 1);
    assert_eq!(count_kind(&diet.cst(), SyntaxKind::BLOCK), 0);
    assert_eq!(count_kind(&diet.cst(), SyntaxKind::BLOCK_STUB), 1);
    assert_eq!(count_kind(&diet.cst(), SyntaxKind::RETURN_STMT), 0);

    let at_class = parse_java_at_raw("src/p/C.java", class_src, ParseMode::Diet);
    assert_eq!(at_class, diet);
    let not_module = parse_java_at_raw("src/not-module-info.java", class_src, ParseMode::Diet);
    assert_eq!(not_module, diet);

    let mod_src = "module com.example { requires java.base; exports com.example.api; }\n";
    for path in ["module-info.java", "src/main/java/module-info.java"] {
        let parsed = parse_java_at_raw(path, mod_src, ParseMode::Diet);
        assert!(parsed.errors.is_empty(), "{path}: {:?}", parsed.errors);
        assert_eq!(parsed.cst().text().to_string(), mod_src);
        assert_eq!(count_kind(&parsed.cst(), SyntaxKind::MODULE_DECL), 1);
        assert_eq!(count_kind(&parsed.cst(), SyntaxKind::BLOCK_STUB), 0);
    }

    let lexed_class: Lexed = lexer::java::token_stream(class_src).into();
    assert_eq!(
        parse_java_at_lexed_raw("src/p/C.java", class_src, &lexed_class, ParseMode::Full),
        full
    );
    let lexed_mod: Lexed = lexer::java::token_stream(mod_src).into();
    assert_eq!(
        parse_java_at_lexed_raw("module-info.java", mod_src, &lexed_mod, ParseMode::Diet),
        parse_java_at_raw("module-info.java", mod_src, ParseMode::Diet)
    );
}

#[test]
fn parse_body_and_run_raw_custom_entries() {
    let body_src = "{ int x = 1; return x; }";
    let lexed_body: Lexed = lexer::java::token_stream(body_src).into();

    for (mode, expected_block, expected_stub, expected_returns) in
        [(ParseMode::Full, 1, 0, 1), (ParseMode::Diet, 0, 1, 0)]
    {
        let mut parser = Parser::new(TokenSource::from_lexed(&lexed_body, body_src), mode);
        let root = parser.start();
        parse_body(&mut parser);
        root.complete(&mut parser, JAVA_FILE_KIND);
        let (green, errors) = TreeSink::new(
            TokenSource::from_lexed(&lexed_body, body_src),
            body_src,
            parser.finish(),
        )
        .finish();
        assert!(errors.is_empty(), "{mode:?}: {errors:?}");
        let cst = SyntaxNode::new_root(green);
        assert_eq!(cst.text().to_string(), body_src);
        assert_eq!(count_kind(&cst, SyntaxKind::BLOCK), expected_block);
        assert_eq!(count_kind(&cst, SyntaxKind::BLOCK_STUB), expected_stub);
        assert_eq!(count_kind(&cst, SyntaxKind::RETURN_STMT), expected_returns);
    }

    let trailing_src = "{ return 1; } trailing";
    let lexed_trailing: Lexed = lexer::java::token_stream(trailing_src).into();

    let strict = run_raw(
        Parser::new(
            TokenSource::from_lexed(&lexed_trailing, trailing_src),
            ParseMode::Full,
        ),
        trailing_src,
        &lexed_trailing,
        JAVA_FILE_KIND,
        Entry {
            grammar: parse_body,
            unread: Some(DiagnosticKind::JUnexpectedInStatement),
        },
        &[],
    );
    assert_eq!(strict.cst().text().to_string(), trailing_src);
    assert_eq!(
        error_kinds(&strict.errors),
        [DiagnosticKind::JUnexpectedInStatement]
    );
    assert_eq!(count_kind(&strict.cst(), SyntaxKind::BLOCK), 1);

    let permissive = run_raw(
        Parser::new(
            TokenSource::from_lexed(&lexed_trailing, trailing_src),
            ParseMode::Full,
        ),
        trailing_src,
        &lexed_trailing,
        JAVA_FILE_KIND,
        Entry {
            grammar: parse_body,
            unread: None,
        },
        &[],
    );
    assert_eq!(permissive.cst().text().to_string(), trailing_src);
    assert!(permissive.errors.is_empty());
    assert_eq!(count_kind(&permissive.cst(), SyntaxKind::BLOCK), 1);
}

#[test]
fn typed_as_entry_points_build_source_file_trees() {
    let unit = parse_java_as::<SourceFile>("class Alpha {}", ParseMode::Full);
    assert!(unit.ok());
    assert_eq!(usize::from(unit.green().text_len()), "class Alpha {}".len());
    let Item::ClassDecl(class) = unit.tree().items().next().expect("one class item") else {
        panic!("expected ClassDecl");
    };
    assert_eq!(trimmed(class.name().unwrap().syntax()), "Alpha");

    let at_unit =
        parse_java_at_as::<SourceFile>("src/Alpha.java", "class Alpha {}", ParseMode::Full);
    assert!(at_unit.ok());
    assert_eq!(at_unit.tree().items().count(), 1);

    let at_mod = parse_java_at_as::<SourceFile>(
        "src/module-info.java",
        "module m { requires java.base; }",
        ParseMode::Diet,
    );
    assert!(at_mod.ok());
    assert!(
        at_mod
            .tree()
            .syntax()
            .children()
            .any(|c| ModuleDecl::cast(c).is_some())
    );

    let module = parse_java_module_as::<SourceFile>("open module app.core { exports app.api; }");
    assert!(module.ok());
    assert!(
        module
            .tree()
            .syntax()
            .children()
            .any(|c| ModuleDecl::cast(c).is_some())
    );

    let ty = parse_java_type_as::<SourceFile>("Map<String, List<Integer>>");
    assert!(ty.ok());
    let parsed_ty = ty
        .tree()
        .syntax()
        .children()
        .find_map(Type::cast)
        .expect("Type child");
    assert!(matches!(parsed_ty, Type::ClassType(_)));

    let tparams = parse_java_type_params_as::<SourceFile>("<T, U extends Comparable<T>>");
    assert!(tparams.ok());
    assert!(
        tparams
            .tree()
            .syntax()
            .children()
            .any(|c| TypeParamList::cast(c).is_some())
    );

    let no_tparams = parse_java_type_params_as::<SourceFile>("NotTypeParams");
    assert!(no_tparams.ok());
    assert_eq!(
        no_tparams.tree().syntax().text().to_string(),
        "NotTypeParams"
    );
    assert!(
        no_tparams
            .tree()
            .syntax()
            .children()
            .all(|c| TypeParamList::cast(c).is_none())
    );

    let expr = parse_java_expr_as::<SourceFile>("1 + 2 * 3");
    assert!(expr.ok());
    let parsed_expr = expr
        .tree()
        .syntax()
        .children()
        .find_map(Expr::cast)
        .expect("Expr child");
    assert!(matches!(parsed_expr, Expr::BinaryExpr(_)));
}

#[test]
fn infix_binding_power_covers_all_operators_and_non_operators() {
    use SyntaxKind as K;

    let tiers: &[(&[SyntaxKind], (u8, u8), bool)] = &[
        (
            &[
                K::EQ,
                K::PLUS_EQ,
                K::MINUS_EQ,
                K::STAR_EQ,
                K::SLASH_EQ,
                K::PERCENT_EQ,
                K::AMP_EQ,
                K::PIPE_EQ,
                K::CARET_EQ,
                K::LT_LT_EQ,
                K::GT_GT_EQ,
                K::GT_GT_GT_EQ,
            ],
            (2, 1),
            true,
        ),
        (&[K::QUESTION], (4, 3), true),
        (&[K::PIPE_PIPE], (6, 7), false),
        (&[K::AMP_AMP], (8, 9), false),
        (&[K::PIPE], (10, 11), false),
        (&[K::CARET], (12, 13), false),
        (&[K::AMP], (14, 15), false),
        (&[K::EQ_EQ, K::BANG_EQ], (16, 17), false),
        (
            &[K::LT, K::GT, K::LT_EQ, K::GT_EQ, K::INSTANCEOF_KW],
            (18, 19),
            false,
        ),
        (&[K::LT_LT, K::GT_GT, K::GT_GT_GT], (20, 21), false),
        (&[K::PLUS, K::MINUS], (22, 23), false),
        (&[K::STAR, K::SLASH, K::PERCENT], (24, 25), false),
    ];

    let mut prev_max_bp = 0u8;
    let mut op_count = 0usize;
    for &(ops, expected_bp, right_assoc) in tiers {
        assert!(expected_bp.0 > prev_max_bp);
        assert_eq!(expected_bp.0 > expected_bp.1, right_assoc, "{ops:?}");
        for &op in ops {
            assert_eq!(infix_binding_power(op), Some(expected_bp), "{op:?}");
            op_count += 1;
        }
        prev_max_bp = expected_bp.0.max(expected_bp.1);
    }
    assert_eq!(op_count, 33);
    assert_eq!(PREFIX_BP, 27);
    assert!(PREFIX_BP > prev_max_bp);

    for non_op in [
        K::BANG,
        K::TILDE,
        K::PLUS_PLUS,
        K::MINUS_MINUS,
        K::DOT,
        K::COLON_COLON,
        K::ARROW,
        K::L_PAREN,
        K::R_PAREN,
        K::L_BRACKET,
        K::COMMA,
        K::COLON,
        K::SEMICOLON,
        K::AT,
        K::IDENT,
        K::INT_LITERAL,
        K::EOF,
    ] {
        assert_eq!(infix_binding_power(non_op), None, "{non_op:?}");
    }
}

#[test]
fn operator_precedence_and_associativity_in_parsed_expressions() {
    let assign = parse_expr_root("a = b += c");
    assert_eq!(assign.kind(), SyntaxKind::ASSIGN_EXPR);
    let assign_children: Vec<SyntaxNode> = assign.children().collect();
    assert_eq!(assign_children.len(), 2);
    assert_eq!(assign_children[0].kind(), SyntaxKind::NAME_EXPR);
    assert_eq!(assign_children[1].kind(), SyntaxKind::ASSIGN_EXPR);
    assert_eq!(trimmed(&assign_children[1]), "b += c");

    let ternary = parse_expr_root("a ? b : c ? d : e");
    assert_eq!(ternary.kind(), SyntaxKind::TERNARY_EXPR);
    let ternary_children: Vec<SyntaxNode> = ternary.children().collect();
    assert_eq!(ternary_children.len(), 3);
    assert_eq!(ternary_children[2].kind(), SyntaxKind::TERNARY_EXPR);
    assert_eq!(trimmed(&ternary_children[2]), "c ? d : e");

    let sub = parse_expr_root("a - b - c");
    assert_eq!(sub.kind(), SyntaxKind::BINARY_EXPR);
    let sub_children: Vec<SyntaxNode> = sub.children().collect();
    assert_eq!(sub_children[0].kind(), SyntaxKind::BINARY_EXPR);
    assert_eq!(trimmed(&sub_children[0]), "a - b");
    assert_eq!(trimmed(&sub_children[1]), "c");

    let mul_add = parse_expr_root("a + b * c");
    assert_eq!(mul_add.kind(), SyntaxKind::BINARY_EXPR);
    let mul_add_children: Vec<SyntaxNode> = mul_add.children().collect();
    assert_eq!(trimmed(&mul_add_children[0]), "a");
    assert_eq!(mul_add_children[1].kind(), SyntaxKind::BINARY_EXPR);
    assert_eq!(trimmed(&mul_add_children[1]), "b * c");

    let unary_mul = parse_expr_root("-a * b");
    assert_eq!(unary_mul.kind(), SyntaxKind::BINARY_EXPR);
    let unary_mul_children: Vec<SyntaxNode> = unary_mul.children().collect();
    assert_eq!(unary_mul_children[0].kind(), SyntaxKind::UNARY_EXPR);
    assert_eq!(trimmed(&unary_mul_children[0]), "-a");
}

#[test]
fn parameterized_type_operand_at_distinguishes_type_operands_from_comparisons() {
    for (source, at, expected) in [
        ("List<String>::new", 1, true),
        ("Map<String, List<Integer>>.Entry", 1, true),
        ("List<String>[]::new", 1, true),
        ("List<@Ann String>::size", 1, true),
        ("List<? extends Number>::size", 1, true),
        ("a < b >> 1", 1, false),
        ("Map<String, List<Integer>>>::x", 1, false),
        ("a < b > c", 1, false),
        ("a < b + c >::x", 1, false),
        ("a < b;", 1, false),
        ("List::new", 1, false),
    ] {
        let lexed: Lexed = lexer::java::token_stream(source).into();
        let parser = Parser::new(TokenSource::from_lexed(&lexed, source), ParseMode::Full);
        let first = parameterized_type_operand_at(&parser, at);
        let second = parameterized_type_operand_at(&parser, at);
        assert_eq!(first, expected, "{source:?} at {at}");
        assert_eq!(second, expected, "memoized result for {source:?} at {at}");
    }

    let method_ref = parse_expr_root("List<String>::new");
    assert_eq!(method_ref.kind(), SyntaxKind::METHOD_REF_EXPR);
    assert_eq!(count_kind(&method_ref, SyntaxKind::TYPE_ARG_LIST), 1);

    let comparison = parse_expr_root("a < b && c > d");
    assert_eq!(comparison.kind(), SyntaxKind::BINARY_EXPR);
    assert_eq!(count_kind(&comparison, SyntaxKind::TYPE_ARG_LIST), 0);
}

#[test]
fn lookahead_angle_and_modifier_memos_isolated_across_token_limits() {
    // AngleMemo: tokens are `Foo`(0) `<`(1) `Bar`(2) `>`(3) `::`(4) `baz`(5).
    // Entering a limit at 3 hides `>`, so the scan caches a non-closed result
    // for view_end=3; leaving the limit restores `>` and must not reuse it.
    let angle_src = "Foo<Bar>::baz";
    let angle_lexed: Lexed = lexer::java::token_stream(angle_src).into();
    let mut angle_parser = Parser::new(
        TokenSource::from_lexed(&angle_lexed, angle_src),
        ParseMode::Full,
    );
    let angle_limit = angle_parser.enter_token_limit(3, None);
    assert!(!parameterized_type_operand_at(&angle_parser, 1));
    angle_parser.leave_token_limit(&angle_limit);
    assert!(parameterized_type_operand_at(&angle_parser, 1));

    // ModifierMemo: tokens are `{`(0) `abstract`(1) `final`(2) `sealed`(3)
    // `class`(4) `C`(5) `{`(6) `}`(7) `}`(8). Under limit 4 (`class` hidden),
    // scanning modifiers from `abstract` memoizes pos 2 (`final`) -> Ok(3) for
    // view_end=4. After restoring the full view (view_end=9), parsing from pos
    // 2 must not reuse that truncated entry and must recognize `class C {}`.
    let mod_src = "{ abstract final sealed class C {} }";
    let mod_lexed: Lexed = lexer::java::token_stream(mod_src).into();
    let mut mod_parser = Parser::new(
        TokenSource::from_lexed(&mod_lexed, mod_src),
        ParseMode::Full,
    );
    let cp = mod_parser.checkpoint();
    let mod_limit = mod_parser.enter_token_limit(4, None);
    parse_body(&mut mod_parser);
    assert_eq!(
        mod_parser.scans.modifiers.0.borrow().get(&(2, 4)),
        Some(&Ok(3))
    );
    mod_parser.rollback(cp);
    mod_parser.leave_token_limit(&mod_limit);

    let root = mod_parser.start();
    mod_parser.bump(); // `{`
    mod_parser.bump(); // `abstract`
    parse_body(&mut mod_parser);
    while mod_parser.has_remaining_tokens() {
        mod_parser.bump();
    }
    root.complete(&mut mod_parser, JAVA_FILE_KIND);
    assert_eq!(
        mod_parser.scans.modifiers.0.borrow().get(&(3, 9)),
        Some(&Ok(4))
    );
    let (green, _) = TreeSink::new(
        TokenSource::from_lexed(&mod_lexed, mod_src),
        mod_src,
        mod_parser.finish(),
    )
    .finish();
    let cst = SyntaxNode::new_root(green);
    assert_eq!(cst.text().to_string(), mod_src);
    assert_eq!(count_kind(&cst, SyntaxKind::CLASS_DECL), 1);
}

#[test]
fn types_primitives_arrays_var_and_qualified_annotated_generics() {
    for prim in [
        "boolean", "byte", "short", "int", "long", "float", "double", "char", "void",
    ] {
        let raw = parse_java_type_raw(prim);
        assert!(raw.errors.is_empty(), "{prim}: {:?}", raw.errors);
        let cst = raw.cst();
        assert_eq!(cst.text().to_string(), prim);
        assert_eq!(
            cst.first_child().unwrap().kind(),
            SyntaxKind::PRIMITIVE_TYPE
        );
    }

    let ann_prim = parse_java_type_raw("@NonNull int");
    assert!(ann_prim.errors.is_empty());
    assert_eq!(count_kind(&ann_prim.cst(), SyntaxKind::PRIMITIVE_TYPE), 1);
    assert_eq!(count_kind(&ann_prim.cst(), SyntaxKind::ANNOTATION), 1);

    let arr = parse_java_type_raw("String @A [] @B []");
    assert!(arr.errors.is_empty());
    assert_eq!(arr.cst().text().to_string(), "String @A [] @B []");
    assert_eq!(
        arr.cst().first_child().unwrap().kind(),
        SyntaxKind::ARRAY_TYPE
    );
    assert_eq!(count_kind(&arr.cst(), SyntaxKind::DIMENSIONS), 1);
    assert_eq!(count_kind(&arr.cst(), SyntaxKind::ANNOTATION), 2);

    let var_ty = parse_java_type_as::<SourceFile>("var");
    assert!(var_ty.ok());
    assert!(matches!(
        var_ty.tree().syntax().first_child().and_then(Type::cast),
        Some(Type::VarType(_))
    ));

    let var_generic = parse_java_type_raw("var<String>");
    assert!(var_generic.errors.is_empty());
    assert_eq!(count_kind(&var_generic.cst(), SyntaxKind::VAR_TYPE), 1);
    assert_eq!(count_kind(&var_generic.cst(), SyntaxKind::TYPE_ARG_LIST), 1);

    let inner = parse_java_type_raw("Outer<A>.@Ann Inner<B>");
    assert!(inner.errors.is_empty());
    assert_eq!(inner.cst().text().to_string(), "Outer<A>.@Ann Inner<B>");
    assert_eq!(
        inner.cst().first_child().unwrap().kind(),
        SyntaxKind::CLASS_TYPE
    );
    assert_eq!(count_kind(&inner.cst(), SyntaxKind::TYPE_ARG_LIST), 2);
    assert_eq!(count_kind(&inner.cst(), SyntaxKind::ANNOTATION), 1);

    let qual_arr = parse_java_type_raw("pkg.Outer<@A X>.@B Inner<@C Y>[]");
    assert!(qual_arr.errors.is_empty());
    assert_eq!(
        qual_arr.cst().first_child().unwrap().kind(),
        SyntaxKind::ARRAY_TYPE
    );
    assert_eq!(count_kind(&qual_arr.cst(), SyntaxKind::ANNOTATION), 3);
    assert_eq!(count_kind(&qual_arr.cst(), SyntaxKind::TYPE_ARG_LIST), 2);
}

#[test]
fn types_nested_closing_angles_wildcards_and_diamond() {
    let nested_two = parse_java_type_raw("Map<String, List<Integer>>");
    assert!(nested_two.errors.is_empty());
    assert_eq!(
        nested_two.cst().text().to_string(),
        "Map<String, List<Integer>>"
    );
    assert_eq!(count_kind(&nested_two.cst(), SyntaxKind::TYPE_ARG_LIST), 2);

    let nested_three = parse_java_type_raw("Map<String, List<Optional<Integer>>>");
    assert!(nested_three.errors.is_empty());
    assert_eq!(
        nested_three.cst().text().to_string(),
        "Map<String, List<Optional<Integer>>>"
    );
    assert_eq!(
        count_kind(&nested_three.cst(), SyntaxKind::TYPE_ARG_LIST),
        3
    );

    for (src, expected_anns) in [
        ("List<?>", 0),
        ("List<? extends Number>", 0),
        ("List<? super Integer>", 0),
        ("List<@Ann ?>", 1),
        ("List<@A ? extends @B Number>", 2),
    ] {
        let raw = parse_java_type_raw(src);
        assert!(raw.errors.is_empty(), "{src}: {:?}", raw.errors);
        assert_eq!(raw.cst().text().to_string(), src);
        assert_eq!(
            count_kind(&raw.cst(), SyntaxKind::WILDCARD_TYPE),
            1,
            "{src}"
        );
        assert_eq!(
            count_kind(&raw.cst(), SyntaxKind::ANNOTATION),
            expected_anns,
            "{src}"
        );
    }

    let diamond_new = parse_expr_root("new ArrayList<>()");
    assert_eq!(diamond_new.kind(), SyntaxKind::NEW_EXPR);
    assert_eq!(count_kind(&diamond_new, SyntaxKind::TYPE_ARG_LIST), 1);
    assert_eq!(count_kind(&diamond_new, SyntaxKind::TYPE_ARG), 0);

    let standalone_diamond = parse_java_type_raw("List<>");
    assert_eq!(standalone_diamond.cst().text().to_string(), "List<>");
    assert_eq!(
        error_kinds(&standalone_diamond.errors),
        [DiagnosticKind::JExpectedType]
    );

    let qualified_after_diamond = parse_java_expr_as::<SourceFile>("new Outer<>.Inner()");
    assert_eq!(
        error_kinds(qualified_after_diamond.errors()),
        [DiagnosticKind::JExpectedType]
    );
}

#[test]
fn types_intersection_bounds_and_malformed_type_args_and_wildcards() {
    let cast = parse_expr_root("(Runnable & @Ann Serializable) x");
    assert_eq!(cast.kind(), SyntaxKind::CAST_EXPR);
    assert_eq!(count_kind(&cast, SyntaxKind::CLASS_TYPE), 2);
    assert_eq!(count_kind(&cast, SyntaxKind::ANNOTATION), 1);

    for (src, expected) in [
        ("List<String, >", &[DiagnosticKind::JExpectedType][..]),
        (
            "List<123>",
            &[DiagnosticKind::JUnexpectedInTypeArgumentList],
        ),
        ("List<String Foo", &[DiagnosticKind::JExpectedGt]),
        ("List<? extends >", &[DiagnosticKind::JExpectedType]),
        ("List<? 123>", &[DiagnosticKind::JUnexpectedInWildcardType]),
        (
            "List<? extends 123>",
            &[DiagnosticKind::JUnexpectedInWildcardType],
        ),
    ] {
        let raw = parse_java_type_raw(src);
        assert_eq!(raw.cst().text().to_string(), src);
        assert_eq!(error_kinds(&raw.errors), expected, "{src}");
    }
}

#[test]
fn type_parameters_bounds_and_malformed_recovery() {
    let ok = parse_java_type_params_as::<SourceFile>("<@A T extends A & B & @B C, U>");
    assert!(ok.ok());
    let cst = ok.tree().syntax().clone();
    assert_eq!(count_kind(&cst, SyntaxKind::TYPE_PARAM_LIST), 1);
    assert_eq!(count_kind(&cst, SyntaxKind::TYPE_PARAM), 2);
    assert_eq!(count_kind(&cst, SyntaxKind::TYPE_BOUND), 1);
    assert_eq!(count_kind(&cst, SyntaxKind::ANNOTATION), 2);

    for (src, expected) in [
        ("<@Ann>", &[DiagnosticKind::JUnexpectedInType][..]),
        ("<int>", &[DiagnosticKind::JExpectedIdent]),
        ("<T @Ann>", &[DiagnosticKind::JUnexpectedInTypeParams]),
        ("<123>", &[DiagnosticKind::JUnexpectedInTypeParameterList]),
        ("<T extends >", &[DiagnosticKind::JExpectedType]),
        ("<T ;", &[DiagnosticKind::JExpectedGt]),
        ("<T", &[DiagnosticKind::JPrematureEOF]),
    ] {
        let parsed = parse_java_type_params_as::<SourceFile>(src);
        assert_eq!(parsed.tree().syntax().text().to_string(), src);
        assert_eq!(error_kinds(parsed.errors()), expected, "{src}");
    }
}

#[test]
fn lookahead_yield_statement_vs_calls_fields_assignments_and_labels() {
    for (stmt, inner_kind) in [
        ("yield 1;", SyntaxKind::LITERAL_EXPR),
        ("yield (x);", SyntaxKind::PAREN_EXPR),
        ("yield (Map<String, Integer>) x;", SyntaxKind::CAST_EXPR),
        ("yield () -> 1;", SyntaxKind::LAMBDA_EXPR),
        ("yield (a, b) -> a + b;", SyntaxKind::LAMBDA_EXPR),
        ("yield ++x;", SyntaxKind::UNARY_EXPR),
    ] {
        let (node, errors) = parse_stmt_in_method(stmt);
        assert!(errors.is_empty(), "{stmt}: {errors:?}");
        assert_eq!(node.kind(), SyntaxKind::YIELD_STMT, "{stmt}");
        assert_eq!(node.first_child().unwrap().kind(), inner_kind, "{stmt}");
    }

    for (stmt, expected_stmt_kind, expected_inner_kind) in [
        ("yield();", SyntaxKind::EXPR_STMT, SyntaxKind::CALL_EXPR),
        ("yield(a, b);", SyntaxKind::EXPR_STMT, SyntaxKind::CALL_EXPR),
        ("yield = 1;", SyntaxKind::EXPR_STMT, SyntaxKind::ASSIGN_EXPR),
        ("yield.foo();", SyntaxKind::EXPR_STMT, SyntaxKind::CALL_EXPR),
        ("yield++;", SyntaxKind::EXPR_STMT, SyntaxKind::POSTFIX_EXPR),
        (
            "yield: for (;;) { break yield; }",
            SyntaxKind::LABELED_STMT,
            SyntaxKind::NAME,
        ),
    ] {
        let (node, errors) = parse_stmt_in_method(stmt);
        assert!(errors.is_empty(), "{stmt}: {errors:?}");
        assert_eq!(node.kind(), expected_stmt_kind, "{stmt}");
        assert_eq!(
            node.first_child().unwrap().kind(),
            expected_inner_kind,
            "{stmt}"
        );
    }
    let (field_call, _) = parse_stmt_in_method("yield.foo();");
    assert_eq!(count_kind(&field_call, SyntaxKind::FIELD_ACCESS_EXPR), 1);

    let (missing_val, missing_errors) = parse_stmt_in_method("yield;");
    assert_eq!(missing_val.kind(), SyntaxKind::YIELD_STMT);
    assert_eq!(missing_errors, [DiagnosticKind::JYieldMissingValue]);
}

#[test]
fn lookahead_casts_vs_lambdas_vs_parenthesized_expressions() {
    for src in [
        "(int) x",
        "(String) x",
        "(List<Map<String, Integer>>) x",
        "(int) -b",
        "(A) ~b",
        "(Runnable & Serializable) x",
    ] {
        let expr = parse_expr_root(src);
        assert_eq!(expr.kind(), SyntaxKind::CAST_EXPR, "{src}");
    }

    for src in [
        "() -> 1",
        "(x) -> x + 1",
        "(a, b) -> a + b",
        "(int a, String b) -> a",
        "(var a, var b) -> a",
        "(final @Ann String... xs) -> xs",
        "(List<String> xs) -> xs",
    ] {
        let expr = parse_expr_root(src);
        assert_eq!(expr.kind(), SyntaxKind::LAMBDA_EXPR, "{src}");
    }

    for (src, expected_root) in [
        ("(x)", SyntaxKind::PAREN_EXPR),
        ("(a + b)", SyntaxKind::PAREN_EXPR),
        ("(a) - b", SyntaxKind::BINARY_EXPR),
        ("(a) + b", SyntaxKind::BINARY_EXPR),
    ] {
        let expr = parse_expr_root(src);
        assert_eq!(expr.kind(), expected_root, "{src}");
        assert_eq!(count_kind(&expr, SyntaxKind::CAST_EXPR), 0, "{src}");
        assert_eq!(count_kind(&expr, SyntaxKind::LAMBDA_EXPR), 0, "{src}");
        assert!(count_kind(&expr, SyntaxKind::PAREN_EXPR) >= 1, "{src}");
    }

    let bad_empty_bound = parse_java_expr_as::<SourceFile>("(A & ) x");
    assert_eq!(
        error_kinds(bad_empty_bound.errors()),
        [DiagnosticKind::JExpectedType]
    );

    let bad_ann_bound = parse_java_expr_as::<SourceFile>("(A & @Ann) x");
    assert_eq!(
        error_kinds(bad_ann_bound.errors()),
        [DiagnosticKind::JUnexpectedInIntersectionType]
    );
}

#[test]
fn lookahead_sealed_non_sealed_and_record_contextual_keywords() {
    let decls_src = "\
sealed class Shape permits Circle {}
non-sealed class Circle extends Shape {}
sealed interface I permits J {}
non-sealed interface J extends I {}
record Point(int x, int y) {
    void f() {
        record Local(int a) {}
    }
}
";
    let decls = parse_java_raw(decls_src, ParseMode::Full);
    assert!(decls.errors.is_empty(), "{:?}", error_kinds(&decls.errors));
    let cst = decls.cst();
    assert_eq!(cst.text().to_string(), decls_src);
    assert_eq!(count_kind(&cst, SyntaxKind::CLASS_DECL), 2);
    assert_eq!(count_kind(&cst, SyntaxKind::INTERFACE_DECL), 2);
    assert_eq!(count_kind(&cst, SyntaxKind::RECORD_DECL), 2);

    let ident_src = "\
class UsesContextualAsIdent {
    int sealed = 1;
    int non = 2;
    int record = 3;
    void f() {
        int diff = non - sealed;
        sealed = diff;
        record = sealed;
        record r = null;
        record s;
        sealed t = null;
    }
}
";
    let idents = parse_java_raw(ident_src, ParseMode::Full);
    assert!(
        idents.errors.is_empty(),
        "{:?}",
        error_kinds(&idents.errors)
    );
    let ident_cst = idents.cst();
    assert_eq!(ident_cst.text().to_string(), ident_src);
    assert_eq!(count_kind(&ident_cst, SyntaxKind::RECORD_DECL), 0);
    assert_eq!(count_kind(&ident_cst, SyntaxKind::FIELD_DECL), 3);
    assert_eq!(count_kind(&ident_cst, SyntaxKind::LOCAL_VAR_DECL), 4);
    assert_eq!(count_kind(&ident_cst, SyntaxKind::BINARY_EXPR), 1);
    assert_eq!(count_kind(&ident_cst, SyntaxKind::ASSIGN_EXPR), 2);
}
