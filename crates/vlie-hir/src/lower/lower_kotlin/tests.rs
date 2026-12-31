// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Regression unit tests for Kotlin HIR lowering and Kotlin syntax sites.

use rowan::GreenNodeBuilder;
use vlie_common::{SyntaxKind, depth};
use vlie_def::TypeRef;
use vlie_parser::SyntaxNode;
use vlie_salsa::TestDb;

use crate::lower::lower_kotlin::driver::{run_block, run_expr, run_stmt_or_expr};
use crate::lower::test_support::{raw, with_ctx};
use crate::{
    BodyWithSourceMap, ConventionSiteKind, Expr, FunctionLoc, Literal, LiteralKind, MISSING_NAME,
    Pat, ScopeKind, Stmt, body_base_offset, file_annotation_bodies, function_body, validate_body,
};

fn with_kotlin_fun(
    source: &str,
    fun_name: &str,
    check: impl for<'db> FnOnce(
        &'db dyn vlie_salsa::Db,
        vlie_salsa::SourceFile,
        FunctionLoc<'db>,
        &BodyWithSourceMap<'db>,
    ),
) {
    let mut db = TestDb::new();
    let (sf, file_id) = db.add_kotlin(source);
    db.seal_workspace();
    let db = db.db();
    let tree = vlie_def::queries::item_tree(db, sf);
    let func = tree
        .items
        .iter()
        .enumerate()
        .find_map(|(top_idx, item)| match item {
            vlie_def::Item::Function(f) if f.name.as_str() == fun_name => {
                Some(FunctionLoc::of_member(
                    db,
                    file_id,
                    vlie_def::ItemLoc::top_level(top_idx as u32),
                    0,
                ))
            }
            _ => None,
        })
        .expect("target Kotlin function");
    let body = function_body(db, func);
    let violations = validate_body(&body.body);
    assert!(violations.is_empty(), "body violations: {violations:?}");
    check(db, sf, func, &body);
}

#[test]
fn deeply_nested_local_fun_with_context_params_does_not_overflow_stack() {
    let nest = depth::MAX_DEPTH as usize + 100;
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(move || {
            let mut b = GreenNodeBuilder::new();
            for _ in 0..nest {
                b.start_node(raw(SyntaxKind::KT_FUN_DECL));
                b.start_node(raw(SyntaxKind::KT_CONTEXT_RECEIVER_LIST));
                b.start_node(raw(SyntaxKind::KT_PARAM));
                b.start_node(raw(SyntaxKind::KT_NAME));
                b.token(raw(SyntaxKind::IDENT), "c");
                b.finish_node();
                b.token(raw(SyntaxKind::COLON), ":");
                b.start_node(raw(SyntaxKind::KT_USER_TYPE));
                b.start_node(raw(SyntaxKind::KT_NAME_REF));
                b.token(raw(SyntaxKind::IDENT), "A");
                b.finish_node();
                b.finish_node();
                // Malformed default on context parameter must not recurse or
                // pollute `param_defaults`.
                b.token(raw(SyntaxKind::EQ), "=");
                b.start_node(raw(SyntaxKind::KT_LITERAL_EXPR));
                b.token(raw(SyntaxKind::INT_LITERAL), "1");
                b.finish_node();
                b.finish_node(); // KT_PARAM
                b.finish_node(); // KT_CONTEXT_RECEIVER_LIST
                b.token(raw(SyntaxKind::KT_FUN_KW), "fun");
                b.start_node(raw(SyntaxKind::KT_NAME));
                b.token(raw(SyntaxKind::IDENT), "g");
                b.finish_node();
                b.start_node(raw(SyntaxKind::KT_PARAM_LIST));
                b.token(raw(SyntaxKind::L_PAREN), "(");
                b.token(raw(SyntaxKind::R_PAREN), ")");
                b.finish_node();
                b.start_node(raw(SyntaxKind::KT_BLOCK));
                b.token(raw(SyntaxKind::L_BRACE), "{");
            }
            b.start_node(raw(SyntaxKind::KT_LITERAL_EXPR));
            b.token(raw(SyntaxKind::INT_LITERAL), "42");
            b.finish_node();
            for _ in 0..nest {
                b.token(raw(SyntaxKind::R_BRACE), "}");
                b.finish_node(); // KT_BLOCK
                b.finish_node(); // KT_FUN_DECL
            }
            let node = SyntaxNode::new_root(b.finish());
            with_ctx(|ctx| {
                let _ = run_stmt_or_expr(ctx, &node);
                assert!(ctx.param_defaults.is_empty());
            });
        })
        .expect("spawn nested context-param lowering thread")
        .join()
        .expect("deeply nested context-param local fun lowered without overflow");
}

#[test]
fn when_val_wildcard_destructuring_balances_scope_stack() {
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::KT_BLOCK));
    b.token(raw(SyntaxKind::L_BRACE), "{");
    b.start_node(raw(SyntaxKind::KT_WHEN_EXPR));
    b.token(raw(SyntaxKind::KT_WHEN_KW), "when");
    b.start_node(raw(SyntaxKind::KT_WHEN_SUBJECT));
    b.token(raw(SyntaxKind::L_PAREN), "(");
    b.start_node(raw(SyntaxKind::KT_PROPERTY_DECL));
    b.token(raw(SyntaxKind::KT_VAL_KW), "val");
    b.start_node(raw(SyntaxKind::KT_DESTRUCTURING_DECL));
    b.token(raw(SyntaxKind::L_PAREN), "(");
    b.start_node(raw(SyntaxKind::KT_DESTRUCTURING_COMPONENT));
    b.start_node(raw(SyntaxKind::KT_NAME));
    b.token(raw(SyntaxKind::IDENT), "_");
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::R_PAREN), ")");
    b.finish_node(); // KT_DESTRUCTURING_DECL
    b.finish_node(); // KT_PROPERTY_DECL
    b.token(raw(SyntaxKind::R_PAREN), ")");
    b.finish_node(); // KT_WHEN_SUBJECT
    b.start_node(raw(SyntaxKind::KT_WHEN_ENTRY));
    b.token(raw(SyntaxKind::KT_ELSE_KW), "else");
    b.token(raw(SyntaxKind::ARROW), "->");
    b.start_node(raw(SyntaxKind::KT_LITERAL_EXPR));
    b.token(raw(SyntaxKind::INT_LITERAL), "1");
    b.finish_node();
    b.finish_node(); // KT_WHEN_ENTRY
    b.finish_node(); // KT_WHEN_EXPR
    b.start_node(raw(SyntaxKind::KT_PROPERTY_DECL));
    b.token(raw(SyntaxKind::KT_VAL_KW), "val");
    b.start_node(raw(SyntaxKind::KT_NAME));
    b.token(raw(SyntaxKind::IDENT), "after");
    b.finish_node();
    b.token(raw(SyntaxKind::EQ), "=");
    b.start_node(raw(SyntaxKind::KT_LITERAL_EXPR));
    b.token(raw(SyntaxKind::INT_LITERAL), "2");
    b.finish_node();
    b.finish_node(); // KT_PROPERTY_DECL
    b.token(raw(SyntaxKind::R_BRACE), "}");
    b.finish_node(); // KT_BLOCK
    let node = SyntaxNode::new_root(b.finish());

    let mut db = TestDb::new();
    let (_, file_id) = db.add_kotlin("fun f() {}");
    let func = FunctionLoc::of_member(db.db(), file_id, vlie_def::ItemLoc::top_level(0), 0);
    let mut ctx = crate::lower::LoweringCtx::new(db.db(), func);
    let root = run_block(&mut ctx, &node);
    let lowered = ctx.finish(Box::new([]), Some(root));
    let after_stmt = lowered
        .body
        .stmts
        .iter()
        .find_map(|(id, stmt)| match stmt {
            Stmt::Let { pat, .. } => match lowered.body.pats[*pat] {
                Pat::Bind { binding, .. } if lowered.body.bindings[binding].name == "after" => {
                    Some(id)
                }
                _ => None,
            },
            _ => None,
        })
        .expect("`val after` statement");
    let scope = lowered.scopes.stmt_scopes[&after_stmt];
    let inside_when = lowered
        .scopes
        .enclosing(scope)
        .any(|(_, data)| data.kind == ScopeKind::When);
    assert!(
        !inside_when,
        "`when (val (_))` must pop both its subject and when scopes"
    );
}

#[test]
fn do_while_in_expression_position_lowers_to_loop() {
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::KT_DO_WHILE_STMT));
    b.token(raw(SyntaxKind::KT_DO_KW), "do");
    b.start_node(raw(SyntaxKind::KT_BLOCK));
    b.token(raw(SyntaxKind::L_BRACE), "{");
    b.token(raw(SyntaxKind::R_BRACE), "}");
    b.finish_node();
    b.token(raw(SyntaxKind::KT_WHILE_KW), "while");
    b.token(raw(SyntaxKind::L_PAREN), "(");
    b.start_node(raw(SyntaxKind::KT_LITERAL_EXPR));
    b.token(raw(SyntaxKind::KT_FALSE_KW), "false");
    b.finish_node();
    b.token(raw(SyntaxKind::R_PAREN), ")");
    b.finish_node();
    let node = SyntaxNode::new_root(b.finish());

    with_ctx(|ctx| {
        let expr = run_expr(ctx, &node);
        assert!(
            matches!(ctx.exprs[expr], Expr::Loop { .. }),
            "KT_DO_WHILE_STMT in expression position must lower to Expr::Loop"
        );
    });
}

#[test]
fn malformed_for_param_default_does_not_pollute_param_defaults() {
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::KT_FOR_STMT));
    b.token(raw(SyntaxKind::KT_FOR_KW), "for");
    b.token(raw(SyntaxKind::L_PAREN), "(");
    b.start_node(raw(SyntaxKind::KT_PARAM));
    b.start_node(raw(SyntaxKind::KT_NAME));
    b.token(raw(SyntaxKind::IDENT), "x");
    b.finish_node();
    b.token(raw(SyntaxKind::COLON), ":");
    b.start_node(raw(SyntaxKind::KT_USER_TYPE));
    b.start_node(raw(SyntaxKind::KT_NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "Int");
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::EQ), "=");
    b.start_node(raw(SyntaxKind::KT_LITERAL_EXPR));
    b.token(raw(SyntaxKind::INT_LITERAL), "1");
    b.finish_node();
    b.finish_node(); // KT_PARAM
    b.token(raw(SyntaxKind::KT_IN_KW), "in");
    b.start_node(raw(SyntaxKind::KT_NAME_EXPR));
    b.start_node(raw(SyntaxKind::KT_NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "xs");
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::R_PAREN), ")");
    b.start_node(raw(SyntaxKind::KT_BLOCK));
    b.token(raw(SyntaxKind::L_BRACE), "{");
    b.token(raw(SyntaxKind::R_BRACE), "}");
    b.finish_node();
    b.finish_node(); // KT_FOR_STMT
    let node = SyntaxNode::new_root(b.finish());

    with_ctx(|ctx| {
        let _ = run_stmt_or_expr(ctx, &node);
        assert!(
            ctx.param_defaults.is_empty(),
            "malformed for-loop parameter default must not enter Body::param_defaults"
        );
    });
}

#[test]
fn lambda_destructuring_with_comment_and_newline_records_type_and_convention_site() {
    let source = "fun f(xs: List<Pair<Int, String>>) { \
        xs.forEach { (a: /* c */ Int, b:\n String) -> a } }";
    with_kotlin_fun(source, "f", |db, sf, func, lowered| {
        let root = vlie_parser::queries::full_cst(db, sf).cst();
        let base = body_base_offset(db, func);
        let mut found_a = false;
        let mut found_b = false;
        let mut component_calls = Vec::new();
        for (_, stmt) in lowered.body.stmts.iter() {
            let Stmt::Let {
                pat,
                type_ref,
                initializer: Some(init),
                ..
            } = stmt
            else {
                continue;
            };
            let Pat::Bind { binding, .. } = lowered.body.pats[*pat] else {
                continue;
            };
            let name = lowered.body.bindings[binding].name.as_str();
            if name == "a" {
                found_a = true;
                assert!(matches!(
                    type_ref,
                    Some(TypeRef::Named { name, .. }) if name.as_str() == "Int"
                ));
                let ptr = lowered
                    .source_map
                    .binding_map_back
                    .get(binding)
                    .and_then(|p| p.as_ref())
                    .expect("binding CstPtr");
                assert!(ptr.node_in_file(&root, base).is_some());
                component_calls.push(*init);
            } else if name == "b" {
                found_b = true;
                assert!(matches!(
                    type_ref,
                    Some(TypeRef::Named { name, .. }) if name.as_str() == "String"
                ));
                component_calls.push(*init);
            }
        }
        assert!(found_a && found_b);
        for call in component_calls {
            assert!(
                lowered.source_map.convention_sites.iter().any(|site| {
                    site.expr == call && site.kind == ConventionSiteKind::Unnamed
                }),
                "lambda destructuring componentN must record ConventionSiteKind::Unnamed"
            );
        }
    });
}

#[test]
fn when_as_subject_or_condition_of_statement_when_is_expression() {
    with_kotlin_fun(
        "fun f(a: Int, b: Int) { \
         when (when (a) { 1 -> 1 else -> 2 }) { \
             when (b) { 1 -> 1 else -> 2 } -> {} \
         } }",
        "f",
        |_, _, _, lowered| {
            let mut statement_whens = 0;
            let mut expression_whens = 0;
            for (_, expr) in lowered.body.exprs.iter() {
                if let Expr::Match { is_expression, .. } = expr {
                    if *is_expression {
                        expression_whens += 1;
                    } else {
                        statement_whens += 1;
                    }
                }
            }
            assert_eq!(statement_whens, 1, "outer when is a statement");
            assert_eq!(
                expression_whens, 2,
                "both subject and condition inner whens must be expressions"
            );
        },
    );
}

#[test]
fn for_iterator_call_records_report_site() {
    with_kotlin_fun("fun f(xs: List<Int>) { for (x in xs) {} }", "f", |_, _, _, lowered| {
        let iter_call = lowered
            .body
            .exprs
            .iter()
            .find_map(|(id, expr)| match expr {
                Expr::Call { method_name, .. } if method_name == "iterator" => Some(id),
                _ => None,
            })
            .expect("synthetic iterator() call");
        assert!(
            lowered.source_map.report_sites.contains_key(&iter_call),
            "iterator() call must record its report_site at the iterable"
        );
    });
}

#[test]
fn malformed_for_missing_iterable_preserves_body() {
    with_kotlin_fun("fun f() { for (x in ) { body() } }", "f", |_, _, _, lowered| {
        let has_body_call = lowered.body.exprs.iter().any(|(_, expr)| {
            matches!(expr, Expr::Call { method_name, .. } if method_name == "body")
        });
        assert!(
            has_body_call,
            "malformed `for (x in ) {{ body() }}` must preserve its body"
        );
    });
}

#[test]
fn malformed_do_without_while_preserves_body() {
    with_kotlin_fun("fun f() { do { body() } }", "f", |_, _, _, lowered| {
        let (loop_body, step) = lowered
            .body
            .exprs
            .iter()
            .find_map(|(_, expr)| match expr {
                Expr::Loop { body, step, .. } => Some((*body, *step)),
                _ => None,
            })
            .expect("expected Expr::Loop");
        let Expr::Block {
            ref stmts, tail, ..
        } = lowered.body.exprs[loop_body]
        else {
            panic!("expected loop body block");
        };
        let body_has_call = tail
            .into_iter()
            .chain(stmts.iter().filter_map(|&s| match lowered.body.stmts[s] {
                Stmt::Expr(e) => Some(e),
                Stmt::Let { .. } => None,
            }))
            .any(|e| {
                matches!(
                    &lowered.body.exprs[e],
                    Expr::Call { method_name, .. } if method_name == "body"
                )
            });
        assert!(body_has_call, "malformed `do {{ body() }}` must keep body");
        assert!(step.is_some());
    });
}

#[test]
fn malformed_when_entry_without_else_lowers_to_missing_pat() {
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::KT_WHEN_EXPR));
    b.token(raw(SyntaxKind::KT_WHEN_KW), "when");
    b.start_node(raw(SyntaxKind::KT_WHEN_SUBJECT));
    b.token(raw(SyntaxKind::L_PAREN), "(");
    b.start_node(raw(SyntaxKind::KT_NAME_EXPR));
    b.start_node(raw(SyntaxKind::KT_NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "x");
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::R_PAREN), ")");
    b.finish_node();
    b.token(raw(SyntaxKind::L_BRACE), "{");
    b.start_node(raw(SyntaxKind::KT_WHEN_ENTRY));
    b.token(raw(SyntaxKind::ARROW), "->");
    b.start_node(raw(SyntaxKind::KT_LITERAL_EXPR));
    b.token(raw(SyntaxKind::INT_LITERAL), "1");
    b.finish_node();
    b.finish_node(); // KT_WHEN_ENTRY
    b.token(raw(SyntaxKind::R_BRACE), "}");
    b.finish_node(); // KT_WHEN_EXPR
    let node = SyntaxNode::new_root(b.finish());

    with_ctx(|ctx| {
        let root = run_stmt_or_expr(ctx, &node);
        let Expr::Match { ref arms, .. } = ctx.exprs[root] else {
            panic!("expected Expr::Match");
        };
        assert_eq!(arms.len(), 1);
        assert!(
            matches!(ctx.pats[arms[0].pat], Pat::Missing),
            "malformed `-> 1` when entry must lower to Pat::Missing, not Pat::Wild"
        );
        assert!(matches!(
            ctx.source_map.pat_map_back.get(arms[0].pat),
            Some(Some(_))
        ));
    });
}

#[test]
fn kotlin_annotation_body_direct_lookup_lowers_file_top_level_and_member_annotations() {
    let source = "\
@file:A(1)
annotation class A(val v: Int)
@A(2) fun top() {}
@A(3) class C {
    @A(4) val p: Int = 0
    @A(5) fun m() {}
}
";
    let mut db = TestDb::new();
    let (sf, _) = db.add_kotlin(source);
    db.seal_workspace();
    let db = db.db();
    let mut values: Vec<i64> = file_annotation_bodies(db, sf)
        .into_iter()
        .flat_map(|func| {
            let lowered = function_body(db, func);
            lowered
                .body
                .exprs
                .iter()
                .filter_map(|(_, expr)| match expr {
                    Expr::Literal(Literal {
                        kind: LiteralKind::Int(v),
                    }) => Some(*v),
                    _ => None,
                })
                .collect::<Vec<_>>()
        })
        .collect();
    values.sort_unstable();
    assert_eq!(values, [1, 2, 3, 4, 5]);
}

#[test]
fn missing_callable_ref_name_uses_missing_name() {
    with_kotlin_fun("fun f() { Foo:: }", "f", |_, _, _, lowered| {
        let method_name = lowered
            .body
            .exprs
            .iter()
            .find_map(|(_, expr)| match expr {
                Expr::MethodRef { method_name, .. } => Some(method_name.as_str()),
                _ => None,
            })
            .expect("callable ref");
        assert_eq!(method_name, MISSING_NAME);
    });
}
