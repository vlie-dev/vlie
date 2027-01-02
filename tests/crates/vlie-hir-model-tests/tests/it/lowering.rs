// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::FileId;
use vlie_hir_model::lower::{
    LoweringCtx, annotations, kt_value_arg_expr, kt_value_arg_name, node_ident_range,
    node_ident_text, parse_java_int_literal, parse_kotlin_int_literal_checked,
    parse_kotlin_unsigned_literal_checked, ptr_of,
};
use vlie_hir_model::{Binding, Expr, FunctionLoc, Pat, ScopeKind, Stmt, UnaryOp};
use vlie_parse_queries::{AstNode, ParseMode, SyntaxNode, parse_java, parse_kotlin};
use vlie_salsa::VlieDatabase;
use vlie_syntax_kind::SyntaxKind;

fn java(source: &str) -> SyntaxNode {
    parse_java(source, ParseMode::Full).tree().syntax().clone()
}

fn kotlin(source: &str) -> SyntaxNode {
    parse_kotlin(source, ParseMode::Full)
        .tree()
        .syntax()
        .clone()
}

#[test]
fn absent_and_report_only_expressions_preserve_forward_source_lookup() {
    let db = VlieDatabase::new();
    let mut ctx = LoweringCtx::new(&db, FunctionLoc::script(&db, FileId::new(1)));
    let root = java("class A { int x = 1; }");
    let node = root
        .descendants()
        .find(|node| node.kind() == SyntaxKind::FIELD_DECL)
        .unwrap();
    let owner = ctx.alloc_expr_with_ptr(Expr::Missing, &node);
    let absent = ctx.absent_expr(&node);
    let report = ctx.alloc_expr_reported_at(Expr::Missing, &node);
    let owner_pat = ctx.alloc_pat_with_ptr(Pat::Wild, &node);
    let absent_pat = ctx.absent_pat(&node);
    let base = node.text_range().start();
    let mut body = ctx.finish(Box::new([]), Some(owner));
    body.make_relative(base);
    let map = &body.source_map;
    assert_eq!(map.expr_for_node(&node, base), Some(owner));
    assert_eq!(map.expr_node(absent, &root, base), Some(node.clone()));
    assert_eq!(
        map.expr_diagnostic_range_at(&body.body, report, base),
        node.text_range()
    );
    assert_eq!(map.expr_source(report), Some(&None));
    assert_eq!(map.pat_for_node(&node, base), Some(owner_pat));
    assert_eq!(
        map.pat_source(absent_pat)
            .and_then(Option::as_ref)
            .and_then(|ptr| ptr.node_in_file(&root, base)),
        Some(node)
    );
}

#[test]
fn declaration_scope_and_synthetic_bindings_have_distinct_lookup_rules() {
    let db = VlieDatabase::new();
    let mut ctx = LoweringCtx::new(&db, FunctionLoc::script(&db, FileId::new(1)));
    let binding = |name: &str| Binding {
        name: name.into(),
        is_mutable: false,
        annotations: Box::new([]),
    };
    let original = ctx.alloc_binding(binding("x"), None, None);
    let outer_use = ctx.alloc_expr(Expr::LocalRef(original), None);
    let scope = ctx.push_scope(ScopeKind::Block);
    assert_eq!(ctx.scope_depth(), 2);
    let shadow = ctx.alloc_binding(binding("x"), None, None);
    let synthetic = ctx.alloc_synthetic_binding(binding("x"));
    let inner_use = ctx.alloc_expr(Expr::LocalRef(shadow), None);
    assert!(!ctx.push_pattern_scope(&[]));
    assert!(ctx.push_pattern_scope(&[original]));
    let pattern_use = ctx.alloc_expr(Expr::LocalRef(original), None);
    ctx.pop_pattern_scope(true);
    ctx.pop_pattern_scope(false);
    ctx.pop_scope();
    let result = ctx.finish(Box::new([]), None);
    assert_eq!(result.scopes.expr_scopes[&outer_use], result.scopes.root);
    assert_eq!(result.scopes.expr_scopes[&inner_use], scope);
    let pattern_scope = result.scopes.expr_scopes[&pattern_use];
    assert_eq!(
        result
            .scopes
            .bindings_named(scope, "x")
            .map(|(_, b)| b)
            .collect::<Vec<_>>(),
        [shadow, original]
    );
    assert_eq!(
        result
            .scopes
            .bindings_named(pattern_scope, "x")
            .next()
            .map(|(_, b)| b),
        Some(original)
    );
    assert_eq!(result.source_map.binding_source(synthetic), Some(&None));
}

#[test]
fn synthetic_let_and_loop_test_register_side_tables() {
    let db = VlieDatabase::new();
    let mut ctx = LoweringCtx::new(&db, FunctionLoc::script(&db, FileId::new(1)));
    let init = ctx.alloc_expr(Expr::Missing, None);
    let (binding, stmt) = ctx.alloc_synthetic_let("$iterator", init);
    let test = ctx.break_unless(init);
    let lowered = ctx.finish(Box::new([]), Some(test));
    let Stmt::Let {
        pat,
        initializer,
        delegate,
        is_mutable,
        ..
    } = lowered.body.stmts[stmt]
    else {
        panic!("a synthetic let declares a binding")
    };
    assert_eq!(initializer, Some(init));
    assert_eq!(delegate, None);
    assert!(!is_mutable);
    assert_eq!(
        lowered.body.pats[pat],
        Pat::Bind {
            binding,
            subpat: None
        }
    );
    assert_eq!(lowered.body.local_declarations.get(binding), Some(&stmt));
    assert!(lowered.body.loop_condition_tests.contains(&test));
    let Expr::If {
        condition,
        then_branch,
        else_branch: None,
    } = lowered.body.exprs[test]
    else {
        panic!("loop exit test")
    };
    assert!(
        matches!(lowered.body.exprs[condition], Expr::UnaryOp { expr, op: UnaryOp::Not } if expr == init)
    );
    assert!(matches!(
        lowered.body.exprs[then_branch],
        Expr::Break {
            label: None,
            value: None
        }
    ));
}

#[test]
fn java_integer_spelling_preserves_twos_complement_and_decimal_magnitude() {
    for (spelling, expected) in [
        ("0", 0),
        ("0_7", 7),
        ("0XFFFFFFFF", -1),
        ("0b1000_0000", 128),
        ("0xffffffffffffffffL", -1),
        ("2147483648", 2147483648),
        ("9223372036854775808L", i64::MIN),
        ("18446744073709551616L", 0),
    ] {
        assert_eq!(parse_java_int_literal(spelling), expected, "{spelling}");
    }
}

#[test]
fn kotlin_integer_literals_distinguish_signed_and_unsigned_overflow() {
    for (spelling, expected) in [
        ("0", (0, false)),
        ("0x7fff_ffff_ffff_ffffL", (i64::MAX, false)),
        ("9223372036854775808", (i64::MAX, true)),
        ("18446744073709551616", (i64::MAX, true)),
    ] {
        assert_eq!(
            parse_kotlin_int_literal_checked(spelling),
            expected,
            "{spelling}"
        );
    }
    for (spelling, expected) in [
        ("0b101u", (5, false)),
        ("0xffff_ffff_ffff_ffffUL", (u64::MAX, false)),
        ("18446744073709551616uL", (u64::MAX, true)),
    ] {
        assert_eq!(
            parse_kotlin_unsigned_literal_checked(spelling),
            expected,
            "{spelling}"
        );
    }
}

#[test]
fn kotlin_named_argument_value_and_name_are_distinct() {
    let root = kotlin("fun f() = g(`when` = x, 2)");
    let args: Vec<_> = root
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::KT_VALUE_ARG)
        .collect();
    assert_eq!(args.len(), 2);
    assert_eq!(kt_value_arg_name(&args[0]).as_deref(), Some("when"));
    assert_eq!(
        kt_value_arg_expr(&args[0])
            .unwrap()
            .text()
            .to_string()
            .trim(),
        "x"
    );
    assert_eq!(kt_value_arg_name(&args[1]), None);
    assert_eq!(
        kt_value_arg_expr(&args[1])
            .unwrap()
            .text()
            .to_string()
            .trim(),
        "2"
    );
    let label = args[0]
        .children()
        .find(|n| n.kind() == SyntaxKind::KT_NAME_REF)
        .unwrap();
    assert_eq!(node_ident_text(&label).as_deref(), Some("when"));
    assert_eq!(node_ident_range(&label), Some(label.text_range()));
    assert_eq!(ptr_of(&label).node_in_file(&root, 0.into()), Some(label));
}

#[test]
fn annotation_collectors_skip_bodies_and_keep_java_nested_values() {
    let root =
        java("class A { @Outer(a = @Inner(1), b = 2) void f(@P(3) int p) { @Local(4) int x; } }");
    let method = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::METHOD_DECL)
        .unwrap();
    let expressions: Vec<_> = annotations::java_exprs_on(&method)
        .iter()
        .map(|n| n.text().to_string().trim().to_owned())
        .collect();
    assert_eq!(expressions, ["1", "2", "3"]);
    let root = kotlin("@A(1) fun f(@B(2) x: Int) { @C(3) val y = 0 }");
    let method = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::KT_FUN_DECL)
        .unwrap();
    let args = annotations::kotlin_args_on(&method);
    let expressions: Vec<_> = args
        .iter()
        .map(|(expr, _)| expr.as_ref().unwrap().text().to_string().trim().to_owned())
        .collect();
    assert_eq!(expressions, ["1", "2"]);
    assert!(annotations::kotlin_gives_values(&annotations::on_kotlin(
        &method
    )));
}

#[test]
fn switch_label_scopes_are_nested_under_current_declarations() {
    let db = VlieDatabase::new();
    let mut ctx = LoweringCtx::new(&db, FunctionLoc::script(&db, FileId::new(1)));
    let outer = ctx.push_scope(ScopeKind::Block);
    let label_scope = ctx.push_scope(ScopeKind::Pattern);
    let binding = |name: &str| Binding {
        name: name.into(),
        is_mutable: false,
        annotations: Box::new([]),
    };
    let label = ctx.alloc_binding(binding("label"), None, None);
    let inside = ctx.push_scope(ScopeKind::Lambda);
    let use_expr = ctx.alloc_expr(Expr::LocalRef(label), None);
    ctx.pop_scope();
    ctx.pop_scope();
    let current = ctx.push_scope(ScopeKind::Declaration);
    let before = ctx.scope_bindings_len(current);
    let introduced = ctx.alloc_binding(binding("earlier"), None, None);
    assert_eq!(
        ctx.scope_bindings_since(current, before).as_slice(),
        &[introduced]
    );
    ctx.nest_under_current(&[inside, current], outer);
    ctx.pop_scope();
    ctx.pop_scope();
    let body = ctx.finish(Box::new([]), Some(use_expr));
    let scopes = &body.scopes;
    assert_eq!(scopes.get(label_scope).unwrap().parent, Some(current));
    assert_eq!(scopes.get(current).unwrap().parent, Some(outer));
    assert_eq!(scopes.get(inside).unwrap().parent, Some(label_scope));
    assert_eq!(scopes.local_named(use_expr, "earlier"), Some(introduced));
    assert_eq!(scopes.local_named(use_expr, "label"), Some(label));
}

#[test]
fn unlowered_capture_names_include_template_reads_and_escaped_identifiers() {
    let db = VlieDatabase::new();
    let root = kotlin(r#"fun f() = { "hello $first ${second} ${`when`}" }"#);
    let mut ctx = LoweringCtx::new(&db, FunctionLoc::script(&db, FileId::new(1)));
    ctx.record_unlowered_capture_names(&root);
    let map = &ctx.finish(Box::new([]), None).source_map;
    for name in ["f", "first", "second", "when"] {
        assert!(map.may_capture_name(&name.into()), "{name}");
    }
    for name in ["hello", "$first", "`when`", "absent"] {
        assert!(!map.may_capture_name(&name.into()), "{name}");
    }
}

#[test]
fn final_pattern_modifier_is_distinct_from_ordinary_or_annotated_patterns() {
    use vlie_hir_model::lower::pattern_is_final;
    let root = java(
        "class A { boolean f(Object o) { return o instanceof final String a || o instanceof @A String b || o instanceof String c; } }",
    );
    let patterns: Vec<_> = root
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::TYPE_PATTERN)
        .collect();
    assert_eq!(patterns.len(), 3);
    assert!(pattern_is_final(&patterns[0]));
    assert!(!pattern_is_final(&patterns[1]));
    assert!(!pattern_is_final(&patterns[2]));
}

#[test]
fn synthetic_binding_with_pointer_records_syntax_without_publishing_a_name() {
    let db = VlieDatabase::new();
    let mut ctx = LoweringCtx::new(&db, FunctionLoc::script(&db, FileId::new(1)));
    let root = kotlin("fun f() = { (a, b) -> a }");
    let node = root
        .descendants()
        .find(|node| node.kind() == SyntaxKind::KT_LAMBDA_EXPR)
        .unwrap();
    let pointer = ptr_of(&node);
    let named = ctx.alloc_binding(
        Binding {
            name: "$destructured0".into(),
            is_mutable: false,
            annotations: Box::new([]),
        },
        None,
        None,
    );
    let synthetic = ctx.alloc_synthetic_binding_with_ptr(
        Binding {
            name: "$destructured0".into(),
            is_mutable: false,
            annotations: Box::new([]),
        },
        pointer.clone(),
    );
    let result = ctx.finish(Box::new([]), None);
    assert_eq!(
        result.source_map.binding_map.get(&pointer),
        Some(&synthetic)
    );
    assert_eq!(
        result.source_map.binding_source(synthetic),
        Some(&Some(pointer))
    );
    assert_eq!(
        result.source_map.binding_name_range_in_body(synthetic),
        None
    );
    assert_eq!(
        result.source_map.binding_name_ranges_at(0.into()).next(),
        None
    );
    assert_eq!(
        result
            .scopes
            .bindings_named(result.scopes.root, "$destructured0")
            .map(|(_, binding)| binding)
            .collect::<Vec<_>>(),
        [named]
    );
}
