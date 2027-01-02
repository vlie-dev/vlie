// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin-specific source sites read by inference without retaining the CST.

use text_size::{TextRange, TextSize};
use vlie_hir_lower_kotlin::lower_kotlin::sites::record;
use vlie_hir_model::{Expr, InnerClass, ParameterlessLambda};
use vlie_syntax_kind::SyntaxKind;

use crate::synthetic_lowering::with_function;

fn slice(source: &str, range: TextRange) -> &str {
    &source[u32::from(range.start()) as usize..u32::from(range.end()) as usize]
}

#[test]
fn dotted_chain_records_each_name_with_its_source_range() {
    let source = "fun f() = alpha.beta.gamma";
    with_function(source, true, |r, node| {
        let sites = record(&r.body, &r.source_map, node, TextSize::default());
        let (alpha, _) = r
            .body
            .exprs
            .iter()
            .find(|(_, e)| matches!(e, Expr::Path(p) if p.segments[0] == "alpha"))
            .expect("chain start");
        let (beta, _) = r
            .body
            .exprs
            .iter()
            .find(|(_, e)| matches!(e, Expr::FieldAccess { name, .. } if name == "beta"))
            .expect("first selection");
        let gamma = r.body.body_expr.expect("last selection");
        let names = sites.dotted_names_in_body(&alpha).expect("dotted names");
        assert_eq!(
            names
                .iter()
                .map(|(name, range)| (name.as_str(), slice(source, *range)))
                .collect::<Vec<_>>(),
            [("alpha", "alpha"), ("beta", "beta"), ("gamma", "gamma")]
        );
        assert!(sites.is_qualifier_name(&alpha));
        assert!(sites.is_qualifier_name(&beta));
        assert!(!sites.is_qualifier_name(&gamma));
        assert!(sites.dotted_names_in_body(&gamma).is_none());
    });
}

#[test]
fn parenthesized_callable_qualifier_is_still_a_qualifier() {
    with_function("fun f() = (Foo)::class", true, |r, node| {
        let sites = record(&r.body, &r.source_map, node, TextSize::default());
        let (foo, _) = r
            .body
            .exprs
            .iter()
            .find(|(_, e)| matches!(e, Expr::Path(p) if p.segments[0] == "Foo"))
            .expect("name operand");
        assert!(sites.is_qualifier_name(&foo));
        assert!(sites.dotted_names_in_body(&foo).is_none());
    });
}

#[test]
fn nested_parameterless_lambdas_link_to_nearest_parameterless_ancestor() {
    let source = "fun f() = outer { explicit { -> inner { it } }; it }";
    with_function(source, true, |r, node| {
        let sites = record(&r.body, &r.source_map, node, TextSize::default());
        let mut lambdas: Vec<_> = r
            .body
            .exprs
            .iter()
            .filter_map(|(id, e)| {
                if matches!(e, Expr::Lambda { .. }) {
                    Some((r.source_map.expr_source(id)?.as_ref()?.range, id))
                } else {
                    None
                }
            })
            .collect();
        lambdas.sort_by_key(|(range, _)| range.start());
        let [(_, outer), (_, explicit), (_, inner)] = lambdas.as_slice() else {
            panic!("expected three lambdas")
        };
        assert!(sites.is_parameterless_lambda(*outer));
        assert!(!sites.is_parameterless_lambda(*explicit));
        assert!(sites.is_parameterless_lambda(*inner));
        assert_eq!(sites.parameterless_lambda_around(*outer), None);
        assert_eq!(
            sites.parameterless_lambda_around(*inner),
            Some(ParameterlessLambda::Own(*outer))
        );
        let mut reads: Vec<_> = r
            .body
            .exprs
            .iter()
            .filter_map(|(id, e)| {
                if matches!(e, Expr::Path(p) if p.segments[0] == "it") {
                    Some((r.source_map.expr_source(id)?.as_ref()?.range, id))
                } else {
                    None
                }
            })
            .collect();
        reads.sort_by_key(|(range, _)| range.start());
        let [(_, inner_read), (_, outer_read)] = reads.as_slice() else {
            panic!("expected two implicit reads")
        };
        assert_eq!(
            sites.implicit_it(inner_read),
            Some(&ParameterlessLambda::Own(*inner))
        );
        assert_eq!(
            sites.implicit_it(outer_read),
            Some(&ParameterlessLambda::Own(*outer))
        );
    });
}

#[test]
fn string_reference_and_implicit_call_belong_to_same_lambda() {
    with_function(r#"fun f() = outer { "$it"; it() }"#, true, |r, node| {
        let sites = record(&r.body, &r.source_map, node, TextSize::default());
        let (lambda, _) = r
            .body
            .exprs
            .iter()
            .find(|(_, e)| matches!(e, Expr::Lambda { .. }))
            .expect("lambda");
        let (template, _) = r
            .body
            .exprs
            .iter()
            .find(|(_, e)| matches!(e, Expr::Path(p) if p.segments[0] == "it"))
            .expect("template reference");
        let (call, _) = r
            .body
            .exprs
            .iter()
            .find(|(_, e)| matches!(e, Expr::Call { method_name, .. } if method_name == "it"))
            .expect("call");
        assert_eq!(
            sites.implicit_it(&template),
            Some(&ParameterlessLambda::Own(lambda))
        );
        assert_eq!(
            sites.implicit_it(&call),
            Some(&ParameterlessLambda::Own(lambda))
        );
        assert!(sites.dotted_names_in_body(&template).is_none());
    });
}

#[test]
fn it_without_a_parameterless_lambda_has_no_implicit_site() {
    with_function("fun f() = outer { -> it }", true, |r, node| {
        let sites = record(&r.body, &r.source_map, node, TextSize::default());
        let (read, _) = r
            .body
            .exprs
            .iter()
            .find(|(_, e)| matches!(e, Expr::Path(p) if p.segments[0] == "it"))
            .expect("ordinary read");
        assert_eq!(sites.implicit_it(&read), None);
    });
}

#[test]
fn local_declaration_block_and_class_lambda_sites_use_lexical_owner() {
    let source = "fun f() = outer { val local = 1; class Local; object : Base(1) {} }";
    with_function(source, true, |r, node| {
        let sites = record(&r.body, &r.source_map, node, TextSize::default());
        let (lambda, _) = r
            .body
            .exprs
            .iter()
            .find(|(_, e)| matches!(e, Expr::Lambda { .. }))
            .expect("lambda");
        let (binding, _) = r
            .body
            .bindings
            .iter()
            .find(|(_, b)| b.name == "local")
            .expect("local");
        let block = sites
            .local_declaration_block_in_body(binding)
            .expect("lexical block");
        assert!(slice(source, block).contains("val local = 1"));
        assert_eq!(r.body.local_classes.len(), 1);
        assert_eq!(r.body.anonymous_classes.len(), 1);
        let [Some(local)] = sites.local_class_scopes() else {
            panic!("class scope")
        };
        assert_eq!(slice(source, local.declared).trim(), "class Local");
        assert!(local.block.contains_range(local.declared));
        assert_eq!(
            sites.class_lambda(&InnerClass::Local(0)),
            Some(&ParameterlessLambda::Own(lambda))
        );
        assert_eq!(
            sites.class_lambda(&InnerClass::Anonymous(0)),
            Some(&ParameterlessLambda::Own(lambda))
        );
        let [Some(args)] = sites.anonymous_supertype_arguments_in_body() else {
            panic!("superclass arguments")
        };
        assert_eq!(slice(source, *args), "(1)");
    });
}

#[test]
fn relative_source_map_resolves_sites_at_nonzero_body_base() {
    let source = "val unrelated = 0\nfun f() = a.b";
    with_function(source, true, |r, node| {
        let base = node.text_range().start();
        assert_ne!(base, TextSize::default());
        let mut shifted = (*r).clone();
        shifted.make_relative(base);
        let file = node.ancestors().last().unwrap();
        assert_eq!(file.kind(), SyntaxKind::KT_SOURCE_FILE);
        let sites = record(&shifted.body, &shifted.source_map, &file, base);
        let (start, _) = r
            .body
            .exprs
            .iter()
            .find(|(_, e)| matches!(e, Expr::Path(p) if p.segments[0] == "a"))
            .expect("qualifier");
        let names = sites.dotted_names_in_body(&start).expect("resolved chain");
        assert_eq!(
            names
                .iter()
                .map(|(name, range)| (name.as_str(), slice(source, *range)))
                .collect::<Vec<_>>(),
            [("a", "a"), ("b", "b")]
        );
        assert!(sites.is_qualifier_name(&start));
    });
}

#[test]
fn safe_implicit_call_uses_member_name_source_to_find_lambda() {
    with_function("fun f() = outer { receiver?.it() }", true, |r, node| {
        let sites = record(&r.body, &r.source_map, node, TextSize::default());
        let (lambda, _) = r
            .body
            .exprs
            .iter()
            .find(|(_, e)| matches!(e, Expr::Lambda { .. }))
            .expect("lambda");
        let (call, _) = r
            .body
            .exprs
            .iter()
            .find(|(_, e)| matches!(e, Expr::Call { method_name, .. } if method_name == "it"))
            .expect("call");
        assert!(r.source_map.expr_source(call).is_some_and(Option::is_none));
        assert!(r.source_map.member_name_in_body(&call).is_some());
        assert_eq!(
            sites.implicit_it(&call),
            Some(&ParameterlessLambda::Own(lambda))
        );
    });
}

#[test]
fn detached_member_records_enclosing_implicit_lambda_and_own_inner_lambda() {
    let source = "fun outer() = scope { class Local { fun member() { val local = it; nested { it }; local } } }";
    let outer = crate::synthetic_lowering::syntax(source, SyntaxKind::KT_FUN_DECL);
    let member = outer
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::KT_FUN_DECL)
        .nth(1)
        .expect("member function");
    crate::synthetic_lowering::with_ctx(|ctx| {
        let detached =
            vlie_hir_lower_kotlin::lower_detached_kotlin_function(ctx.db, ctx.func, &member);
        let body = &detached.body.body;
        let sites = detached.sites.kotlin();
        let (lambda, _) = body
            .exprs
            .iter()
            .find(|(_, e)| matches!(e, Expr::Lambda { .. }))
            .expect("own lambda");
        assert_eq!(
            sites.parameterless_lambda_around(lambda),
            Some(ParameterlessLambda::Enclosing)
        );
        let mut reads: Vec<_> = body
            .exprs
            .iter()
            .filter_map(|(id, expr)| {
                if matches!(expr, Expr::Path(path) if path.segments[0] == "it") {
                    Some((
                        detached.body.source_map.expr_source(id)?.as_ref()?.range,
                        id,
                    ))
                } else {
                    None
                }
            })
            .collect();
        reads.sort_by_key(|(range, _)| range.start());
        let [(_, capture), (_, own)] = reads.as_slice() else {
            panic!("two implicit parameter reads")
        };
        assert_eq!(
            sites.implicit_it(capture),
            Some(&ParameterlessLambda::Enclosing)
        );
        assert_eq!(
            sites.implicit_it(own),
            Some(&ParameterlessLambda::Own(lambda))
        );
    });
}

#[test]
fn missing_source_nodes_leave_no_derived_qualifiers_or_class_sites() {
    with_function(
        "fun f() = outer { val local = a.b; class Local; object : Base(1) {}; it() }",
        true,
        |r, _| {
            let unrelated =
                crate::synthetic_lowering::syntax("fun unrelated() {}", SyntaxKind::KT_FUN_DECL);
            let sites = record(&r.body, &r.source_map, &unrelated, TextSize::default());
            let (name, _) = r
                .body
                .exprs
                .iter()
                .find(|(_, expr)| matches!(expr, Expr::Path(p) if p.segments[0] == "a"))
                .expect("dotted name");
            assert!(!sites.is_qualifier_name(&name));
            assert!(sites.dotted_names_in_body(&name).is_none());
            let (call, _) = r.body.exprs.iter().find(|(_, expr)| matches!(expr, Expr::Call { method_name, .. } if method_name == "it")).expect("implicit call");
            assert_eq!(sites.implicit_it(&call), None);
            let (local, _) = r
                .body
                .bindings
                .iter()
                .find(|(_, binding)| binding.name == "local")
                .expect("local binding");
            assert_eq!(sites.local_declaration_block_in_body(local), None);
            assert_eq!(sites.local_class_scopes(), &[None]);
            assert_eq!(sites.anonymous_supertype_arguments_in_body(), &[None]);
            assert_eq!(sites.class_lambda(&InnerClass::Local(0)), None);
            assert_eq!(sites.class_lambda(&InnerClass::Anonymous(0)), None);
        },
    );
}

#[test]
fn overflowing_template_and_member_ranges_do_not_resolve_implicit_it() {
    with_function(
        r#"fun f() = outer { "$it"; receiver?.it() }"#,
        true,
        |r, node| {
            let (template, _) = r
                .body
                .exprs
                .iter()
                .find(|(_, e)| matches!(e, Expr::Path(p) if p.segments[0] == "it"))
                .unwrap();
            let (call, _) = r
                .body
                .exprs
                .iter()
                .find(|(_, e)| matches!(e, Expr::Call { method_name, .. } if method_name == "it"))
                .unwrap();
            let mut map = r.source_map.clone();
            let base = TextSize::from(u32::MAX);
            let sites = record(&r.body, &map, node, base);
            assert_eq!(sites.implicit_it(&template), None);
            assert_eq!(sites.implicit_it(&call), None);

            let invalid = TextRange::new(TextSize::from(1), TextSize::from(u32::MAX));
            map.expr_map_back.insert(
                template,
                Some(vlie_hir_model::CstPtr::new(invalid, SyntaxKind::STRING_REF)),
            );
            map.member_names.insert(call, invalid);
            let sites = record(&r.body, &map, node, TextSize::from(1));
            assert_eq!(sites.implicit_it(&template), None);
            assert_eq!(sites.implicit_it(&call), None);
        },
    );
}
