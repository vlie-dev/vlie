// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::common::LoweringTestCase;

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

/// REQ-1003: the type a Java body writes keeps its type-use annotations, on
/// a local, a cast and an array creation's element, and the source map keeps
/// those before a sized dimension, which no type holds (JLS 9.7.4).
#[test]
fn a_java_body_keeps_its_type_use_annotations() {
    let tc = LoweringTestCase::java(
        "class Foo { void bar(Object o) {
            java.util.List<@A String> local = null;
            Object cast = (@A String) o;
            Object made = new @A String @B [3] @C [];
        } }",
        "bar",
    );
    let result = vlie_hir_queries::function_body(&*tc.db, tc.func());
    let annotations = |ty: &vlie_item_tree::TypeRef| match ty {
        vlie_item_tree::TypeRef::Annotated { annotations, .. } => annotations
            .iter()
            .map(|a| a.name.as_str().to_string())
            .collect(),
        _ => Vec::new(),
    };

    let argument = result.body.stmts.iter().find_map(|(_, stmt)| match stmt {
        vlie_hir_queries::Stmt::Let {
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
            vlie_hir_queries::Expr::Cast { target_type, .. } => cast = Some(target_type),
            vlie_hir_queries::Expr::ArrayNew { element_type, .. } => {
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
    let mut tc = LoweringTestCase::java(
        "class A { static int yield(int x) { return x; }
         int f(int x) { switch (x) { case 0: yield(1); default: return 0; } } }",
        "f",
    );
    for release in [11, 13, 14, 17] {
        let versions = vlie_salsa::LanguageVersions::new(
            tc.db.db(),
            std::collections::BTreeMap::new(),
            vlie_core::TargetVersions {
                java: vlie_core::JavaVersion(release),
                ..Default::default()
            },
        );
        tc.db.db_mut().set_language_versions(versions);
        let result = vlie_hir_queries::function_body(tc.db.db(), tc.func());
        let call = result.body.exprs.iter().find_map(|(id, expr)| match expr {
            vlie_hir_queries::Expr::Call {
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
                    .any(|(_, expr)| matches!(expr, vlie_hir_queries::Expr::Yield { .. }))
            );
        }
    }
}

#[test]
fn parenthesized_yield_in_switch_expression_remains_a_yield() {
    let mut tc = LoweringTestCase::java(
        "class A { int f(int x) { return switch (x) { default: { yield(1); } }; } }",
        "f",
    );
    let versions = vlie_salsa::LanguageVersions::new(
        tc.db.db(),
        std::collections::BTreeMap::new(),
        vlie_core::TargetVersions {
            java: vlie_core::JavaVersion(11),
            ..Default::default()
        },
    );
    tc.db.db_mut().set_language_versions(versions);
    let result = vlie_hir_queries::function_body(tc.db.db(), tc.func());
    assert!(
        result
            .body
            .exprs
            .iter()
            .any(|(_, expr)| matches!(expr, vlie_hir_queries::Expr::Yield { .. }))
    );
}

#[test]
fn legacy_yield_call_sites_exclude_the_argument_list() {
    use text_size::{TextRange, TextSize};

    let source = "class A { void f() { yield(1); yield((2)); yield(() -> {}); } }";
    let mut tc = LoweringTestCase::java(source, "f");
    let at = |text: &str| TextSize::of(&source[..source.find(text).unwrap()]);
    for release in [11, 17] {
        let versions = vlie_salsa::LanguageVersions::new(
            tc.db.db(),
            std::collections::BTreeMap::new(),
            vlie_core::TargetVersions {
                java: vlie_core::JavaVersion(release),
                ..Default::default()
            },
        );
        tc.db.db_mut().set_language_versions(versions);
        let body = vlie_hir_queries::function_body(tc.db.db(), tc.func());
        let sites = vlie_hir_queries::body_sites(tc.db.db(), tc.func());
        let base = vlie_hir_queries::body_base_offset(tc.db.db(), tc.func());
        let calls: Vec<_> = body
            .body
            .exprs
            .iter()
            .filter_map(|(id, expr)| match expr {
                vlie_hir_queries::Expr::Call {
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
                    sites
                        .java()
                        .invocation_position_at(call, base)
                        .expect("invocation position"),
                    at(list)
                );
                assert_eq!(
                    sites
                        .java()
                        .argument_site(arg)
                        .expect("argument site")
                        .file_range(base),
                    TextRange::at(at(argument), TextSize::of(argument))
                );
                assert_eq!(
                    sites
                        .java()
                        .argument_site(arg)
                        .expect("argument site")
                        .file_offset(base),
                    at(argument)
                );
            }
            assert!(sites.java().is_argument_lambda(&calls[2].1));
        } else {
            assert!(calls.is_empty());
            assert!(!sites.java().has_argument_lambdas());
        }
    }
}

#[test]
fn switch_label_sites_materialize_against_later_body() {
    let source = "class C { int before() { return 1; } int later(Object o) { return switch (o) { case String s -> 1; default -> 2; }; } }";
    let tc = LoweringTestCase::java(source, "later");
    let db = tc.db.db();
    let func = tc.func();
    let base = vlie_hir_queries::body_base_offset(db, func);
    let body = vlie_hir_queries::function_body(db, func);
    let sites = vlie_hir_queries::body_sites(db, func);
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
            vlie_hir_queries::CaseLabelSite::Default(site)
            | vlie_hir_queries::CaseLabelSite::TypePattern(_, site) => {
                let range = site.file_range(base);
                assert_eq!(site.range_in_body() + base, range);
                Some(source[std::ops::Range::<usize>::from(range)].trim())
            }
            vlie_hir_queries::CaseLabelSite::Other(_) => None,
        })
        .collect();
    assert_eq!(labels, ["String s", "default"]);
}

/// REQ-8366, REQ-9328: every Java declarator has a lexical scope in which
/// the preceding declarators and its own name are declared, but later
/// names are absent. Loop declarations do not escape the loop; switch
/// declaration scopes carry to following colon groups.
#[test]
fn java_declarators_open_distinct_scopes_in_blocks_loops_and_switches() {
    use vlie_hir_queries::{Pat, Stmt};

    for (body, carries_after, inside) in [
        ("int first=1, second=first; int after=second;", true, None),
        (
            "for (int first=1, second=first; first<2; first++) { int within=second; } int after=0;",
            false,
            Some("within"),
        ),
        (
            "switch (key) { case 0: int first=1, second=first; break; default: int carried=second; } int after=0;",
            false,
            Some("carried"),
        ),
    ] {
        let source = format!("class Foo {{ void bar(int key) {{ {body} }} }}");
        let tc = LoweringTestCase::java(&source, "bar");
        let lowered = vlie_hir_queries::function_body(&*tc.db, tc.func());
        let initializer_scope = |name: &str| {
            let initializer = lowered
                .body
                .stmts
                .iter()
                .find_map(|(_, stmt)| {
                    let Stmt::Let {
                        pat, initializer, ..
                    } = stmt
                    else {
                        return None;
                    };
                    let Pat::Bind { binding, .. } = &lowered.body.pats[*pat] else {
                        return None;
                    };
                    (lowered.body.bindings[*binding].name == name)
                        .then_some(*initializer)
                        .flatten()
                })
                .unwrap_or_else(|| panic!("missing initializer {name}"));
            lowered.scopes.scope_of(initializer)
        };
        let visible = |scope, name| lowered.scopes.variables_named(scope, name).next().is_some();
        let first = initializer_scope("first");
        let second = initializer_scope("second");
        assert_ne!(first, second, "{body}");
        assert!(lowered.scopes.encloses(first, second), "{body}");
        assert!(visible(first, "first"));
        assert!(!visible(first, "second"));
        assert!(visible(second, "first"));
        assert!(visible(second, "second"));
        if let Some(name) = inside {
            let scope = initializer_scope(name);
            assert!(visible(scope, "first"), "{body}");
            assert!(visible(scope, "second"), "{body}");
        }
        let after = initializer_scope("after");
        assert_eq!(visible(after, "first"), carries_after, "{body}");
        assert_eq!(visible(after, "second"), carries_after, "{body}");
    }
}
