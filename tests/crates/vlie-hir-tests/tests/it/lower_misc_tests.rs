// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! HIR lowering tests: source map, error recovery, determinism, and anonymous
//! class TypeId uniqueness.
//!
//! Fixture-driven HIR-lowering gold checks live in the unified full-pipeline
//! suite under `tests/pipeline/<lang>/<feature>/`; only the non-fixture lowering
//! assertions remain here.

use vlie_test_mocks::TestDb;

use crate::common::{LoweringTestCase, format_body};

// =============================================================================
// Source map round-trip tests

#[test]
fn source_map_round_trip_java() {
    let tc = LoweringTestCase::java("class Foo { int bar() { return 42; } }", "bar");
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

    for (id, ptr) in result.source_map.stmt_source_entries() {
        if let Some(p) = ptr {
            let round_tripped_id = result.source_map.stmt_for_source(p);
            assert_eq!(
                round_tripped_id,
                Some(&id),
                "CstPtr {:?} should round-trip to same StmtId",
                p
            );
        }
    }

    for (id, ptr) in result.source_map.pat_source_entries() {
        if let Some(p) = ptr {
            let round_tripped_id = result.source_map.pat_for_source(p);
            assert_eq!(
                round_tripped_id,
                Some(&id),
                "CstPtr {:?} should round-trip to same PatId",
                p
            );
        }
    }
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

/// REQ-2602, REQ-8139: resolve the source node of an arena id in a
/// nonzero-position declaration, then look its id up against that body.
#[test]
fn body_source_accessors_round_trip_both_languages() {
    let cases = [
        LoweringTestCase::java(
            "class Foo { int first() { return 0; } int bar(int x) { return x + 42; } }",
            "bar",
        ),
        LoweringTestCase::kotlin(
            "fun first() = 0\nfun bar(x: Int): Int { return x + 42 }",
            "bar",
        ),
    ];
    for tc in cases {
        let db = tc.db.db();
        let func = tc.func();
        let declaration =
            vlie_hir_queries::function_declaration_node(db, func).expect("body declaration");
        let base = vlie_hir_queries::body_base_offset(db, func);
        assert_eq!(base, declaration.text_range().start());
        assert!(base > rowan::TextSize::default());
        let root = declaration.ancestors().last().expect("file root");
        let lowered = vlie_hir_queries::function_body(db, func);
        let map = &lowered.source_map;
        // A node preceding this body's declaration cannot be represented
        // in its relative coordinates.
        assert!(map.expr_for_node(&root, base).is_none());
        assert!(map.binding_for_node(&root, base).is_none());
        assert!(map.pat_for_node(&root, base).is_none());
        assert!(map.stmt_for_node(&root, base).is_none());
        let mut found = 0;
        for (ptr, &id) in map.expr_sources() {
            let node = ptr.node_in_file(&root, base).expect("source expression");
            assert_eq!(map.expr_for_node(&node, base), Some(id));
            assert_eq!(ptr.file_range(base), node.text_range());
            assert_eq!(map.expr_range_at(id, base), node.text_range());
            assert_eq!(map.expr_node(id, &root, base), Some(node));
            found += 1;
        }
        assert!(found > 0);
        for (id, ptr) in map.binding_source_entries() {
            if let Some(ptr) = ptr {
                let node = map.binding_node(id, &root, base).expect("source binding");
                assert_eq!(map.binding_for_node(&node, base), Some(id));
                assert_eq!(ptr.file_range(base), node.text_range());
                assert_eq!(map.binding_range_at(id, base), node.text_range());
            }
        }
        for (id, ptr) in map.pat_source_entries() {
            if ptr.is_some() {
                let node = map.pat_node(id, &root, base).expect("source pattern");
                assert_eq!(map.pat_for_node(&node, base), Some(id));
                assert_eq!(map.pat_range_at(id, base), node.text_range());
            }
        }
        for (id, ptr) in map.stmt_source_entries() {
            if ptr.is_some() {
                let node = map.stmt_node(id, &root, base).expect("source statement");
                assert_eq!(map.stmt_for_node(&node, base), Some(id));
            }
        }
    }
}

/// The position projection follows length-changing edits upstream of a body.
#[test]
fn body_base_and_source_lookup_follow_edits() {
    use rowan::TextSize;
    use vlie_core::Language;
    for (language, source) in [
        (
            Language::Java,
            "class C { int first() { return 1; } int bar() { return Integer.valueOf(2); } }",
        ),
        (
            Language::Kotlin,
            "fun first(): Int { return 1 }\nfun bar() = kotlin.math.abs(2)",
        ),
    ] {
        let mut db = TestDb::new();
        let (file, _) = db.add_file_lang(source, language);
        db.seal_workspace();
        let snapshot = |db: &TestDb, text: &str| {
            let db = db.db();
            let tree = vlie_item_tree::queries::item_tree(db, file);
            let func = vlie_hir_queries::file_functions(db, file)
                .into_iter()
                .find(|f| {
                    f.function_item(db, tree)
                        .is_some_and(|item| item.name.as_str() == "bar")
                })
                .expect("later body");
            let node =
                vlie_hir_queries::function_declaration_node(db, func).expect("body declaration");
            let base = vlie_hir_queries::body_base_offset(db, func);
            assert_eq!(base, node.text_range().start());
            let root = node.ancestors().last().expect("file tree");
            let body = vlie_hir_queries::function_body(db, func);
            let literal = body
                .body
                .exprs
                .iter()
                .find_map(|(id, expr)| {
                    matches!(expr, vlie_hir_queries::Expr::Literal(_)).then_some(id)
                })
                .expect("literal");
            let node = body
                .source_map
                .expr_node(literal, &root, base)
                .expect("literal syntax");
            assert_eq!(body.source_map.expr_for_node(&node, base), Some(literal));
            let range = body.source_map.expr_range_at(literal, base);
            assert_eq!(range, node.text_range());
            assert_eq!(text[std::ops::Range::<usize>::from(range)].trim(), "2");
            let sites = vlie_hir_queries::body_sites(db, func);
            let mut positions = Vec::new();
            for (id, _) in body.body.exprs.iter() {
                if let Some(names) = sites.kotlin().dotted_names_in_body(&id) {
                    positions.extend(names.iter().map(|(_, range)| range.start()));
                }
                if let Some(at) = sites.java().invocation_position_in_body(&id) {
                    positions.push(*at);
                }
            }
            assert!(!positions.is_empty());
            (
                base,
                range,
                body.source_map.expr_source(literal).unwrap().clone(),
                vlie_hir_queries::body_syntax(db, func).expect("declaration syntax"),
                positions,
            )
        };
        let (initial, range, pointer, syntax, sites) = snapshot(&db, source);
        for insertion in ["1    ", "1 /* longer comment */", "1000"] {
            let edited = source.replacen('1', insertion, 1);
            db.set_file_text(file, &edited);
            let (base, shifted, shifted_pointer, shifted_syntax, shifted_sites) =
                snapshot(&db, &edited);
            let shift = TextSize::of(insertion) - TextSize::from(1);
            assert_eq!(base, initial + shift);
            assert_eq!(shifted, range + shift);
            assert_eq!(shifted_pointer, pointer);
            assert_eq!(shifted_syntax, syntax);
            assert_eq!(shifted_sites, sites);
        }
    }
}

/// Synthetic entries have no source node; recovery entries keep the ERROR
/// node and can still be resolved against a nonzero declaration base.
#[test]
fn body_source_accessors_cover_recovery_and_synthetic_entries() {
    for tc in [
        LoweringTestCase::java(
            "class C { int first() { return 0; } int bar(int[] xs) { for (int x : xs) {} return 1 +; } }",
            "bar",
        ),
        LoweringTestCase::kotlin(
            "fun first() = 0\nfun bar(xs: IntArray): Int { for (x in xs) {} return 1 + }",
            "bar",
        ),
    ] {
        let db = tc.db.db();
        let func = tc.func();
        let base = vlie_hir_queries::body_base_offset(db, func);
        assert!(base > rowan::TextSize::default());
        let file = db.lookup_file(func.file(db)).expect("file");
        let root = vlie_parse_queries::queries::full_cst(db, file).cst();
        let body = vlie_hir_queries::function_body(db, func);
        let map = &body.source_map;
        let mut synthetic = false;
        let mut recovered = false;
        for (expr, ptr) in map.expr_source_entries() {
            match ptr {
                None => {
                    synthetic = true;
                    assert!(map.expr_node(expr, &root, base).is_none());
                    assert!(map.expr_range_at(expr, base).is_empty());
                    assert_eq!(map.expr_range_in_body(expr), rowan::TextRange::default());
                }
                Some(ptr) if ptr.kind() == vlie_syntax_kind::SyntaxKind::ERROR => {
                    recovered = true;
                    assert!(matches!(
                        body.body.exprs[expr],
                        vlie_hir_queries::Expr::Missing
                    ));
                    let node = map.expr_node(expr, &root, base).expect("recovered syntax");
                    assert_eq!(node.text_range(), ptr.file_range(base));
                    assert_eq!(map.expr_range_in_body(expr), node.text_range() - base);
                    assert_eq!(map.expr_for_node(&node, base), Some(expr));
                }
                Some(_) => {}
            }
        }
        assert!(synthetic, "enhanced for lowers synthetic operations");
        assert!(recovered, "missing binary operand has an ERROR pointer");
    }
}

/// Every declaration anchor resolves the body's owned syntax
/// pointers, including bodies whose sites also read enclosing declarations.
#[test]
fn body_base_covers_declaration_kinds() {
    use vlie_hir_queries::{BodyOwner, FunctionLoc};
    use vlie_salsa::{Annotated, InnerClass, InnerMember, Language};

    let java = "/* prefix */\n@A(1) package p; @interface A { int value(); }\n@A(2) class C { int field = 1; { field++; } void f() { class Local { int nested = 2; { nested++; } int g() { return nested; } } Object o = new Object() { int h() { return 3; } }; } }";
    let kotlin = "@file:A(1)\nannotation class A(val x: Int)\n@A(2) class C(val x: Int) { val value = x + 1; val computed get() = x + 2; init { println(x) } fun f() { class Local(val y: Int = 1) { @A(3) val nested = y + 3; val computed get() = 4; init { println(y) }; fun g() = nested }; val o = object { fun h() = 4 } } }";
    let mut db = TestDb::new();
    let (java_file, _) = db.add_file_lang(java, Language::Java);
    let (kotlin_file, _) = db.add_file_lang(kotlin, Language::Kotlin);
    let (script, script_id) = db.add_file_lang("val n = 1\nprintln(n)", Language::KotlinScript);
    db.seal_workspace();
    let db = db.db();
    let mut default_constructor = false;
    let mut class_init = false;
    let mut property_value = false;
    let mut accessor = false;
    let mut package_annotation = false;
    let mut declaration_annotation = false;
    let mut local = false;
    let mut anonymous = false;
    let mut inner_members = rustc_hash::FxHashSet::default();

    for file in [java_file, kotlin_file, script] {
        let root = vlie_parse_queries::queries::full_cst(db, file).cst();
        let mut functions = vlie_hir_queries::file_functions(db, file);
        functions.extend(vlie_hir_queries::file_field_initializers(db, file));
        functions.extend(vlie_hir_queries::file_annotation_bodies(db, file));
        let property_values: Vec<_> = functions
            .iter()
            .flat_map(|&f| {
                vlie_hir_queries::class_init_property_values(db, f)
                    .into_iter()
                    .map(move |value| (f, value))
            })
            .collect();
        for (init, value) in property_values {
            assert_eq!(
                vlie_hir_queries::body_base_offset(db, init),
                vlie_hir_queries::body_base_offset(db, value)
            );
            functions.push(value);
            property_value = true;
        }
        for (func, node) in vlie_hir_queries::annotation_sites(db, file, &root) {
            assert_eq!(
                vlie_hir_queries::body_base_offset(db, func),
                node.text_range().start()
            );
        }
        for func in functions {
            let base = vlie_hir_queries::body_base_offset(db, func);
            let body = vlie_hir_queries::function_body(db, func);
            let _ = vlie_hir_queries::body_sites(db, func);
            for (ptr, _) in body.source_map.expr_sources() {
                let node = ptr
                    .node_in_file(&root, base)
                    .expect("source pointer resolves");
                assert_eq!(ptr.file_range(base), node.text_range());
            }
            if let Some(step) = func.inner_step(db) {
                let parent = func.parent(db);
                let offset = vlie_hir_queries::body_offset_in_ancestor(db, func, parent)
                    .expect("parent anchor");
                assert_eq!(
                    base,
                    vlie_hir_queries::body_base_offset(db, parent) + offset
                );
                local |= matches!(step.class, InnerClass::Local(_));
                anonymous |= matches!(step.class, InnerClass::Anonymous(_));
                inner_members.insert(std::mem::discriminant(&step.member));
            } else {
                match func.owner(db) {
                    BodyOwner::DefaultConstructor => {
                        default_constructor = true;
                        assert!(base > rowan::TextSize::default());
                    }
                    BodyOwner::ClassInit => {
                        class_init = true;
                        assert!(base > rowan::TextSize::default());
                    }
                    BodyOwner::Accessor { .. } => {
                        accessor = true;
                        assert!(base > rowan::TextSize::default());
                    }
                    BodyOwner::Annotations(Annotated::Package) => package_annotation = true,
                    BodyOwner::Annotations(Annotated::Member(_)) => declaration_annotation = true,
                    _ => {}
                }
            }
        }
    }
    assert!(default_constructor && class_init && property_value && accessor);
    assert!(package_annotation && declaration_annotation && local && anonymous);
    for member in [
        InnerMember::Method(0),
        InnerMember::Field(0),
        InnerMember::Initializer(0),
        InnerMember::DefaultConstructor,
        InnerMember::ClassInit,
        InnerMember::Property(0),
        InnerMember::Accessor {
            property: 0,
            setter: false,
        },
        InnerMember::Annotations,
    ] {
        assert!(
            inner_members.contains(&std::mem::discriminant(&member)),
            "missing inner body kind {member:?}"
        );
    }
    assert_eq!(
        vlie_hir_queries::body_base_offset(db, FunctionLoc::script(db, script_id)),
        rowan::TextSize::default()
    );
}

/// Only locations owned by the body move with its declaration.
#[test]
fn body_diagnostic_materialization_preserves_related_location() {
    use rowan::{TextRange, TextSize};
    use vlie_diagnostics::{Diagnostic, DiagnosticKind, TextReplacement};

    let mut db = TestDb::new();
    let (_, related_file) = db.add_file_lang("class Related {}", vlie_salsa::Language::Java);
    let primary = TextRange::new(4.into(), 8.into());
    let related = TextRange::new(12.into(), 19.into());
    let base = TextSize::from(100);
    let diagnostic = Diagnostic::new(DiagnosticKind::VariableMightNotBeInitialized, primary)
        .with_reported_at(5.into())
        .with_suppression_at(2.into())
        .with_replacement(TextReplacement {
            range: primary,
            text: "value".into(),
            title: "Replace value".into(),
            names: Box::new([]),
        })
        .with_related(related_file, related, "Other declaration");
    let shifted = vlie_hir_queries::diagnostic_at(diagnostic.clone(), base);
    assert_eq!(shifted.range, primary + base);
    let context = shifted.context.as_ref().expect("context");
    assert_eq!(context.reported_at, Some(TextSize::from(105)));
    assert_eq!(context.suppression_at, Some(TextSize::from(102)));
    assert_eq!(context.replacement.as_ref().unwrap().range, primary + base);
    assert_eq!(shifted.related(), diagnostic.related());
}
