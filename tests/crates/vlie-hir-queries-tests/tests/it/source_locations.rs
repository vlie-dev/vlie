// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::common::LoweringTestCase;
use vlie_salsa::TestDb;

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
        assert!(map.pat_for_node(&root, base).is_none());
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
                assert_eq!(
                    map.binding_map
                        .get(&vlie_hir_queries::CstPtr::from_node(&node, base)),
                    Some(&id)
                );
                assert_eq!(ptr.file_range(base), node.text_range());
                assert_eq!(map.binding_range_at(id, base), node.text_range());
            }
        }
        for (id, _) in lowered.body.pats.iter() {
            if let Some(Some(ptr)) = map.pat_source(id) {
                let node = ptr.node_in_file(&root, base).expect("source pattern");
                assert_eq!(map.pat_for_node(&node, base), Some(id));
                assert_eq!(map.pat_range_at(id, base), node.text_range());
            }
        }
        for (id, _) in lowered.body.stmts.iter() {
            if let Some(Some(ptr)) = map.stmt_source(id) {
                let node = ptr.node_in_file(&root, base).expect("source statement");
                assert_eq!(
                    map.stmt_map
                        .get(&vlie_hir_queries::CstPtr::from_node(&node, base)),
                    Some(&id)
                );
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
