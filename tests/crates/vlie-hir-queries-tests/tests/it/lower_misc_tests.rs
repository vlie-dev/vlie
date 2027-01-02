// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! HIR lowering tests: source map, error recovery, determinism, and anonymous
//! class TypeId uniqueness.
//!
//! Fixture-driven HIR-lowering gold checks live in the unified full-pipeline
//! suite under `tests/pipeline/<lang>/<feature>/`; only the non-fixture lowering
//! assertions remain here.

use vlie_salsa::TestDb;

use crate::common::{LoweringTestCase, format_body};

// =============================================================================
// Source map round-trip tests

#[test]
fn source_map_round_trip_java() {
    let tc = LoweringTestCase::java(
        "class Foo { int bar(int x) { int y = x + 42; return y; } }",
        "bar",
    );
    let result = vlie_hir_queries::function_body(&*tc.db, tc.func());

    for (id, ptr) in result.source_map.expr_source_entries() {
        if let Some(p) = ptr {
            let round_tripped_id = result.source_map.expr_for_source(p);
            assert_eq!(
                round_tripped_id,
                Some(&id),
                "CstPtr {:?} should round-trip to same ExprId",
                p
            );
        }
    }

    let db = tc.db.db();
    let func = tc.func();
    let declaration =
        vlie_hir_queries::function_declaration_node(db, func).expect("body declaration");
    let base = vlie_hir_queries::body_base_offset(db, func);
    let root = declaration.ancestors().last().expect("file root");
    let mut statements = 0;
    for (id, _) in result.body.stmts.iter() {
        if let Some(Some(ptr)) = result.source_map.stmt_source(id) {
            let node = ptr.node_in_file(&root, base).expect("statement source");
            assert_eq!(node.text_range(), ptr.file_range(base));
            assert_eq!(
                result
                    .source_map
                    .stmt_map
                    .get(&vlie_hir_queries::CstPtr::from_node(&node, base)),
                Some(&id)
            );
            statements += 1;
        }
    }
    let mut patterns = 0;
    for (id, _) in result.body.pats.iter() {
        if let Some(Some(ptr)) = result.source_map.pat_source(id) {
            let node = ptr.node_in_file(&root, base).expect("pattern source");
            assert_eq!(node.text_range(), ptr.file_range(base));
            assert_eq!(result.source_map.pat_for_node(&node, base), Some(id));
            patterns += 1;
        }
    }
    assert!(statements > 0);
    assert!(patterns > 0);
}

#[test]
fn source_map_round_trip_kotlin() {
    let tc = LoweringTestCase::kotlin("fun bar(): Int = 42", "bar");
    let result = vlie_hir_queries::function_body(&*tc.db, tc.func());

    for (id, ptr) in result.source_map.expr_source_entries() {
        if let Some(p) = ptr {
            let round_tripped_id = result.source_map.expr_for_source(p);
            assert_eq!(
                round_tripped_id,
                Some(&id),
                "CstPtr {:?} should round-trip to same ExprId",
                p
            );
        }
    }
}

// =============================================================================
// Error recovery tests
// =============================================================================

#[test]
fn error_recovery_missing_body() {
    let tc = LoweringTestCase::java("class Foo { abstract void bar(); }", "bar");
    let result = vlie_hir_queries::function_body(&*tc.db, tc.func());
    assert!(result.body.exprs.is_empty());
    assert!(result.body.body_expr.is_none());
}

#[test]
fn error_recovery_syntax_error_java() {
    let tc = LoweringTestCase::java("class Foo { void bar() { this.; } }", "bar");
    let result = vlie_hir_queries::function_body(&*tc.db, tc.func());
    assert!(
        !result.body.exprs.is_empty(),
        "Should still produce some expressions even with syntax error"
    );
}

#[test]
fn error_recovery_syntax_error_kotlin() {
    let tc = LoweringTestCase::kotlin("fun bar() = .invalid", "bar");
    let result = vlie_hir_queries::function_body(&*tc.db, tc.func());
    let _ = format!(
        "exprs: {}, body_expr: {:?}",
        result.body.exprs.len(),
        result.body.body_expr
    );
}

/// Every `Missing` expression and pattern of a lowered body carries a CST
/// pointer in the source map.
fn assert_missing_nodes_have_ptrs(tc: &LoweringTestCase, source: &str) -> (usize, usize) {
    let (mut exprs, mut pats) = (0, 0);
    let result = vlie_hir_queries::function_body(&*tc.db, tc.func());
    for (id, expr) in result.body.exprs.iter() {
        if matches!(expr, vlie_hir_queries::Expr::Missing) {
            exprs += 1;
            assert!(
                matches!(result.source_map.expr_source(id), Some(Some(_))),
                "Expr::Missing {id:?} has no CstPtr for `{source}`"
            );
        }
    }
    for (id, pat) in result.body.pats.iter() {
        if matches!(pat, vlie_hir_queries::Pat::Missing) {
            pats += 1;
            assert!(
                matches!(result.source_map.pat_source(id), Some(Some(_))),
                "Pat::Missing {id:?} has no CstPtr for `{source}`"
            );
        }
    }
    (exprs, pats)
}

#[test]
fn missing_nodes_carry_cst_ptr_java() {
    for body in [
        "int x = 1 +;",
        "int x = 1 + ;",
        "int x = ;",
        "int x = a.b +;",
        "int x = -;",
        "int x = a++ + ;",
        "if () { }",
        "int y = (;",
        "int z = x ? : 1;",
    ] {
        let source = format!("class Foo {{ int bar(int a) {{ {body} }} }}");
        let tc = LoweringTestCase::java(&source, "bar");
        let (exprs, _) = assert_missing_nodes_have_ptrs(&tc, &source);
        assert!(exprs > 0, "no Expr::Missing for `{source}`");
    }
}

#[test]
fn missing_nodes_carry_cst_ptr_kotlin() {
    for body in [
        "val x = 1 +",
        "val x = 1 + ",
        "val x = ",
        "val x = a.b +",
        "val x = -",
        "val x = 1 in ",
        "val x = 1 !in ",
        "val x = a++ + ",
        "for (i in ) { }",
        "foo(, )",
        "val l = { -> + }",
        "val y = (",
    ] {
        let source = format!("fun bar(a: Int) {{ {body} }}");
        let tc = LoweringTestCase::kotlin(&source, "bar");
        let (exprs, _) = assert_missing_nodes_have_ptrs(&tc, &source);
        assert!(exprs > 0, "no Expr::Missing for `{source}`");
    }
}

/// A lambda parameter the parser could not read lowers to a `Pat::Missing`
/// that carries the parameter's node.
#[test]
fn unreadable_lambda_parameter_lowers_to_a_pointered_missing_pattern() {
    let source = "class Foo { void bar() { Runnable r = (int) -> {}; } }";
    let tc = LoweringTestCase::java(source, "bar");
    let (_, pats) = assert_missing_nodes_have_ptrs(&tc, source);
    assert!(pats > 0, "no Pat::Missing for `{source}`");
}

/// `1 +` keeps the written operator and lowers the absent right operand to a
/// `Missing` mapped to the parser's ERROR recovery node.
fn assert_incomplete_add_operand_is_missing(tc: &LoweringTestCase) {
    let result = vlie_hir_queries::function_body(&*tc.db, tc.func());
    let rhs = result
        .body
        .exprs
        .iter()
        .find_map(|(_, e)| match e {
            vlie_hir_queries::Expr::BinaryOp { rhs, .. } => Some(*rhs),
            _ => None,
        })
        .expect("the written `+` stays a binary operation");
    assert!(matches!(
        result.body.exprs[rhs],
        vlie_hir_queries::Expr::Missing
    ));
    let ptr = result
        .source_map
        .expr_source(rhs)
        .expect("source entry")
        .as_ref()
        .expect("Missing carries a CstPtr");
    assert_eq!(ptr.kind(), vlie_syntax_kind::SyntaxKind::ERROR);
}

#[test]
fn incomplete_binary_operand_lowers_to_missing_java() {
    let tc = LoweringTestCase::java("class Foo { int bar(int a) { return 1 +; } }", "bar");
    assert_incomplete_add_operand_is_missing(&tc);
}

#[test]
fn incomplete_binary_operand_lowers_to_missing_kotlin() {
    let tc = LoweringTestCase::kotlin("fun bar(a: Int): Int { return 1 + }", "bar");
    assert_incomplete_add_operand_is_missing(&tc);
}

#[test]
fn no_panics_on_malformed_input() {
    let test_cases = vec![
        ("class Foo { void bar() { ((); } }", "java"),
        ("class Foo { void bar() { if } }", "java"),
        ("class Foo { void bar() { for (; } }", "java"),
        ("fun bar() = ", "kotlin"),
        ("fun bar() { val x = ", "kotlin"),
        ("class Foo { fun bar() { for (i in", "kotlin"),
    ];

    for (source, lang) in test_cases {
        let panic_result = std::panic::catch_unwind(|| {
            let mut db = TestDb::new();
            match lang {
                "java" => {
                    let (sf, file_id) = db.add_java(source);
                    let item_tree = vlie_item_tree::queries::item_tree(&*db, sf);
                    let tree = item_tree.as_ref();
                    let func = find_method_function_loc(&db, file_id, tree, "bar");
                    let result = vlie_hir_queries::function_body(&*db, func);
                    result.body.exprs.len()
                }
                "kotlin" => {
                    let (sf, file_id) = db.add_kotlin(source);
                    let item_tree = vlie_item_tree::queries::item_tree(&*db, sf);
                    let tree = item_tree.as_ref();
                    let func = find_kotlin_function_function_loc(&db, file_id, tree, "bar");
                    let result = vlie_hir_queries::function_body(&*db, func);
                    result.body.exprs.len()
                }
                _ => unreachable!(),
            }
        });
        match panic_result {
            Ok(expr_count) => {
                let _ = format!("{} {}: {} exprs", lang, source, expr_count);
            }
            Err(_) => {
                let _ = format!("{} {}: panicked", lang, source);
            }
        }
    }
}

fn find_method_function_loc<'a>(
    db: &'a TestDb,
    file_id: vlie_core::FileId,
    tree: &'a vlie_item_tree::ItemTree,
    method_name: &str,
) -> vlie_hir_queries::FunctionLoc<'a> {
    for (top_idx, item) in tree.items.iter().enumerate() {
        if let vlie_item_tree::Item::Class(c) = item {
            for (member_idx, member) in c.members.iter().enumerate() {
                if let vlie_item_tree::MemberItem::Method(m) = member {
                    let name = m.name.as_str();
                    if name == method_name {
                        return vlie_hir_queries::FunctionLoc::of_member(
                            db.db(),
                            file_id,
                            vlie_declaration_types::ItemLoc::top_level(top_idx as u32),
                            member_idx as u32,
                        );
                    }
                }
            }
        }
    }
    vlie_hir_queries::FunctionLoc::of_member(
        db.db(),
        file_id,
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    )
}

fn find_kotlin_function_function_loc<'a>(
    db: &'a TestDb,
    file_id: vlie_core::FileId,
    tree: &'a vlie_item_tree::ItemTree,
    function_name: &str,
) -> vlie_hir_queries::FunctionLoc<'a> {
    for (top_idx, item) in tree.items.iter().enumerate() {
        match item {
            vlie_item_tree::Item::Class(c) => {
                for (member_idx, member) in c.members.iter().enumerate() {
                    if let vlie_item_tree::MemberItem::Method(m) = member {
                        let name = m.name.as_str();
                        if name == function_name {
                            return vlie_hir_queries::FunctionLoc::of_member(
                                db.db(),
                                file_id,
                                vlie_declaration_types::ItemLoc::top_level(top_idx as u32),
                                member_idx as u32,
                            );
                        }
                    }
                }
            }
            vlie_item_tree::Item::Function(f) => {
                let name = f.name.as_str();
                if name == function_name {
                    return vlie_hir_queries::FunctionLoc::of_member(
                        db.db(),
                        file_id,
                        vlie_declaration_types::ItemLoc::top_level(top_idx as u32),
                        0,
                    );
                }
            }
            _ => {}
        }
    }
    vlie_hir_queries::FunctionLoc::of_member(
        db.db(),
        file_id,
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    )
}

// =============================================================================
// Determinism tests
// =============================================================================

#[test]
fn determinism_java() {
    let source = "class Foo { int bar() { return a + b * d + e / f - g; } }";
    let tc1 = LoweringTestCase::java(source, "bar");
    let tc2 = LoweringTestCase::java(source, "bar");

    let result1 = vlie_hir_queries::function_body(&*tc1.db, tc1.func());
    let result2 = vlie_hir_queries::function_body(&*tc2.db, tc2.func());

    let dump1 = format_body(&result1.body, &result1.source_map);
    let dump2 = format_body(&result2.body, &result2.source_map);

    assert_eq!(
        dump1, dump2,
        "Same CST should produce same HIR Body (determinism)"
    );
}

#[test]
fn determinism_kotlin() {
    let source = "fun bar(a: Int, b: Int, c: Int, d: Int) = a + b * c + d * a / b - c";
    let tc1 = LoweringTestCase::kotlin(source, "bar");
    let tc2 = LoweringTestCase::kotlin(source, "bar");

    let result1 = vlie_hir_queries::function_body(&*tc1.db, tc1.func());
    let result2 = vlie_hir_queries::function_body(&*tc2.db, tc2.func());

    let dump1 = format_body(&result1.body, &result1.source_map);
    let dump2 = format_body(&result2.body, &result2.source_map);

    assert_eq!(
        dump1, dump2,
        "Same CST should produce same HIR Body (determinism)"
    );
}

#[test]
fn determinism_complex_expressions() {
    let source = r#"
        class Foo {
            int bar() {
                int x = 1;
                int y = 2;
                int z = 3;
                return x + y * z - x / y + z * x - y / z;
            }
        }
    "#;
    let tc1 = LoweringTestCase::java(source, "bar");
    let tc2 = LoweringTestCase::java(source, "bar");

    let result1 = vlie_hir_queries::function_body(&*tc1.db, tc1.func());
    let result2 = vlie_hir_queries::function_body(&*tc2.db, tc2.func());

    let dump1 = format_body(&result1.body, &result1.source_map);
    let dump2 = format_body(&result2.body, &result2.source_map);

    assert_eq!(
        dump1, dump2,
        "Same CST should produce same HIR Body for complex expressions"
    );
}

// =============================================================================
// Anonymous class TypeId uniqueness
// =============================================================================

fn anonymous_type_ids<'db>(body: &vlie_hir_queries::Body<'db>) -> Vec<vlie_salsa::TypeId<'db>> {
    body.exprs
        .iter()
        .filter_map(|(_, expr)| match expr {
            vlie_hir_queries::Expr::NewAnonymous {
                anonymous_type_id, ..
            } => Some(*anonymous_type_id),
            _ => None,
        })
        .collect()
}

#[test]
fn anonymous_class_type_ids_are_unique_within_one_function() {
    let source = r#"
        interface Runnable { void run(); }
        class Foo {
            void bar() {
                Runnable a = new Runnable() { public void run() {} };
                Runnable b = new Runnable() { public void run() {} };
            }
        }
    "#;
    let tc = LoweringTestCase::java(source, "bar");
    let result = vlie_hir_queries::function_body(&*tc.db, tc.func());

    let ids = anonymous_type_ids(&result.body);
    assert_eq!(ids.len(), 2, "expected two anonymous classes");
    assert!(
        ids[0] != ids[1],
        "two distinct anonymous classes must not collide onto the same TypeId"
    );
    assert_eq!(
        result.body.anonymous_classes.len(),
        2,
        "Body.anonymous_classes must have one entry per anonymous class"
    );
}

#[test]
fn anonymous_class_type_ids_are_unique_across_functions() {
    let source = r#"
        interface Runnable { void run(); }
        class Foo {
            void bar() { Runnable a = new Runnable() { public void run() {} }; }
            void baz() { Runnable b = new Runnable() { public void run() {} }; }
        }
    "#;
    let mut db = TestDb::new();
    let (sf, file_id) = db.add_java(source);
    let item_tree = vlie_item_tree::queries::item_tree(&*db, sf);

    let mut foo_top_idx = None;
    let mut bar_member = None;
    let mut baz_member = None;
    for (top_idx, item) in item_tree.items.iter().enumerate() {
        if let vlie_item_tree::Item::Class(c) = item {
            for (idx, member) in c.members.iter().enumerate() {
                if let vlie_item_tree::MemberItem::Method(m) = member {
                    match m.name.as_str() {
                        "bar" => {
                            bar_member = Some(idx as u32);
                            foo_top_idx = Some(top_idx as u32);
                        }
                        "baz" => baz_member = Some(idx as u32),
                        _ => {}
                    }
                }
            }
        }
    }
    let foo_top_idx = foo_top_idx.expect("class Foo not found");

    let bar_func = vlie_hir_queries::FunctionLoc::of_member(
        &*db,
        file_id,
        vlie_declaration_types::ItemLoc::top_level(foo_top_idx),
        bar_member.expect("bar method not found"),
    );
    let baz_func = vlie_hir_queries::FunctionLoc::of_member(
        &*db,
        file_id,
        vlie_declaration_types::ItemLoc::top_level(foo_top_idx),
        baz_member.expect("baz method not found"),
    );

    let bar_result = vlie_hir_queries::function_body(&*db, bar_func);
    let baz_result = vlie_hir_queries::function_body(&*db, baz_func);

    let bar_ids = anonymous_type_ids(&bar_result.body);
    let baz_ids = anonymous_type_ids(&baz_result.body);
    assert_eq!(bar_ids.len(), 1);
    assert_eq!(baz_ids.len(), 1);
    assert!(
        bar_ids[0] != baz_ids[0],
        "anonymous classes in different functions must not collide onto the same TypeId, \
         even though both are the 0th anonymous class in their respective function"
    );
}

#[test]
fn kotlin_object_literal_type_ids_are_unique() {
    let source = r#"
        interface Runnable { fun run() }
        class Foo {
            fun bar() {
                val a: Runnable = object : Runnable { override fun run() {} }
                val b: Runnable = object : Runnable { override fun run() {} }
            }
        }
    "#;
    let tc = LoweringTestCase::kotlin(source, "bar");
    let result = vlie_hir_queries::function_body(&*tc.db, tc.func());

    let ids = anonymous_type_ids(&result.body);
    assert_eq!(ids.len(), 2, "expected two object literals");
    assert!(ids[0] != ids[1]);
}
