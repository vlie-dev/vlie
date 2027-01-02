// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::common::JavaCase;

#[test]
fn source_map_round_trip_java() {
    let tc = JavaCase::new("class Foo { int bar(int input) { int value = input; return 42; } }");
    let result = tc.lower_method("bar");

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

    let root = tc.root();
    let base = text_size::TextSize::default();
    let mut statements = 0;
    for (id, _) in result.body.stmts.iter() {
        if let Some(Some(ptr)) = result.source_map.stmt_source(id) {
            let node = ptr
                .node_in_file(&root, base)
                .expect("statement source node");
            let round_tripped = vlie_hir_model::CstPtr::from_node(&node, base);
            assert_eq!(result.source_map.stmt_map.get(&round_tripped), Some(&id));
            statements += 1;
        }
    }
    assert!(statements > 0);

    let mut patterns = 0;
    for (id, _) in result.body.pats.iter() {
        if let Some(Some(ptr)) = result.source_map.pat_source(id) {
            let node = ptr.node_in_file(&root, base).expect("pattern source node");
            assert_eq!(result.source_map.pat_for_node(&node, base), Some(id));
            patterns += 1;
        }
    }
    assert!(patterns > 0);
}

/// REQ-1003: the type a Java body writes keeps its type-use annotations, on
/// a local, a cast and an array creation's element, and the source map keeps
/// those before a sized dimension, which no type holds (JLS 9.7.4).
#[test]
fn a_java_body_keeps_its_type_use_annotations() {
    let tc = JavaCase::new(
        "class Foo { void bar(Object o) {
            java.util.List<@A String> local = null;
            Object cast = (@A String) o;
            Object made = new @A String @B [3] @C [];
        } }",
    );
    let result = tc.lower_method("bar");
    let annotations = |ty: &vlie_item_tree::TypeRef| match ty {
        vlie_item_tree::TypeRef::Annotated { annotations, .. } => annotations
            .iter()
            .map(|a| a.name.as_str().to_string())
            .collect(),
        _ => Vec::new(),
    };

    let argument = result.body.stmts.iter().find_map(|(_, stmt)| match stmt {
        vlie_hir_model::Stmt::Let {
            type_ref: Some(vlie_item_tree::TypeRef::Named { type_args, .. }),
            ..
        } => type_args.first(),
        _ => None,
    });
    assert_eq!(annotations(argument.unwrap()), ["A"]);

    let mut cast = None;
    let mut made = None;
    for (id, expr) in result.body.exprs.iter() {
        match expr {
            vlie_hir_model::Expr::Cast { target_type, .. } => cast = Some(target_type),
            vlie_hir_model::Expr::ArrayNew { element_type, .. } => {
                made = Some((id, element_type));
            }
            _ => {}
        }
    }
    assert_eq!(annotations(cast.unwrap()), ["A"]);
    let (creation, element) = made.unwrap();
    assert_eq!(annotations(element), ["C"]);
    let vlie_item_tree::TypeRef::Array { element: inner, .. } = element.unannotated() else {
        panic!("the unsized dimension belongs to the element type");
    };
    assert_eq!(annotations(inner), ["A"]);
    let sized: Vec<Vec<String>> = result
        .source_map
        .dimension_annotations(creation)
        .expect("dimension annotations")
        .iter()
        .map(|dimension| dimension.iter().map(|a| a.name.to_string()).collect())
        .collect();
    assert_eq!(sized, [["B"]]);
}

#[test]
fn parenthesized_yield_is_a_call_below_java_14() {
    let source = "class A { static int yield(int x) { return x; }
         int f(int x) { switch (x) { case 0: yield(1); default: return 0; } } }";
    for release in [8, 11, 13, 14, 17] {
        let tc = JavaCase::with_release(source, release);
        let result = tc.lower_method("f");
        let call = result.body.exprs.iter().find_map(|(id, expr)| match expr {
            vlie_hir_model::Expr::Call {
                method_name,
                receiver: None,
                args,
                ..
            } if method_name == "yield" && args.len() == 1 => Some(id),
            _ => None,
        });
        if release < 14 {
            let call = call.expect("yield(1) must lower to an unqualified call");
            assert!(result.body.statement_exprs.contains(&call));
            assert!(result.source_map.member_name_in_body(&call).is_some());
            assert!(result.source_map.invocation_site_in_body(&call).is_some());
        } else {
            assert!(call.is_none());
            assert!(
                result
                    .body
                    .exprs
                    .iter()
                    .any(|(_, expr)| matches!(expr, vlie_hir_model::Expr::Yield { .. }))
            );
        }
    }
}

#[test]
fn parenthesized_yield_in_switch_expression_remains_a_yield() {
    let tc = JavaCase::with_release(
        "class A { int f(int x) { return switch (x) { default: { yield(1); } }; } }",
        11,
    );
    let result = tc.lower_method("f");
    assert!(
        result
            .body
            .exprs
            .iter()
            .any(|(_, expr)| matches!(expr, vlie_hir_model::Expr::Yield { .. }))
    );
}

#[test]
fn legacy_yield_call_sites_exclude_the_argument_list() {
    use text_size::{TextRange, TextSize};

    let source = "class A { void f() { yield(1); yield((2)); yield(() -> {}); } }";
    let at = |text: &str| TextSize::of(&source[..source.find(text).unwrap()]);
    for release in [11, 17] {
        let tc = JavaCase::with_release(source, release);
        let body = tc.lower_method("f");
        let sites = tc.sites(&body);
        let base = TextSize::default();
        let calls: Vec<_> = body
            .body
            .exprs
            .iter()
            .filter_map(|(id, expr)| match expr {
                vlie_hir_model::Expr::Call {
                    args, method_name, ..
                } if method_name == "yield" => Some((id, args[0])),
                _ => None,
            })
            .collect();
        if release == 11 {
            assert_eq!(calls.len(), 3);
            for ((call, arg), (list, argument)) in
                calls
                    .iter()
                    .zip([("(1)", "1"), ("((2))", "(2)"), ("(() -> {})", "() -> {}")])
            {
                assert_eq!(
                    *sites
                        .invocation_position_in_body(call)
                        .expect("invocation position")
                        + base,
                    at(list)
                );
                assert_eq!(
                    sites
                        .argument_site(arg)
                        .expect("argument site")
                        .range_in_body()
                        + base,
                    TextRange::at(at(argument), TextSize::of(argument))
                );
                assert_eq!(
                    sites
                        .argument_site(arg)
                        .expect("argument site")
                        .offset_in_body()
                        + base,
                    at(argument)
                );
            }
            assert!(sites.is_argument_lambda(&calls[2].1));
        } else {
            assert!(calls.is_empty());
            assert!(sites.argument_lambdas.is_empty());
        }
    }
}

#[test]
fn switch_label_sites_materialize_against_later_body() {
    let source = "class C { int before() { return 1; } int later(Object o) { return switch (o) { case String s -> 1; default -> 2; }; } }";
    let tc = JavaCase::new(source);
    let base = tc.method("later").text_range().start();
    let mut body = tc.lower_method("later");
    body.make_relative(base);
    let mut sites = vlie_hir_model::BodySites {
        java: vlie_hir_lower_java::lower_java::sites::record(
            &body.body,
            &body.source_map,
            &tc.root(),
            base,
        ),
        ..Default::default()
    };
    sites.make_relative(base);
    let cases = body
        .body
        .exprs
        .iter()
        .find_map(|(id, _)| sites.java().switch_cases(&id))
        .expect("switch cases");
    let labels: Vec<_> = cases
        .iter()
        .flat_map(|case| case.labels.iter())
        .filter_map(|label| match *label {
            vlie_hir_model::CaseLabelSite::Default(site)
            | vlie_hir_model::CaseLabelSite::TypePattern(_, site) => {
                let range = site.range_in_body() + base;
                Some(source[std::ops::Range::<usize>::from(range)].trim())
            }
            vlie_hir_model::CaseLabelSite::Other(_) => None,
        })
        .collect();
    assert_eq!(labels, ["String s", "default"]);
}
