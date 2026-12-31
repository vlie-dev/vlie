// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Regression unit tests for Java HIR lowering and Java syntax sites.

use rowan::GreenNodeBuilder;
use vlie_common::SyntaxKind;
use vlie_def::TypeRef;
use vlie_parser::SyntaxNode;
use vlie_salsa::TestDb;

use crate::lower::lower_java::driver::run_stmt_or_expr;
use crate::lower::test_support::{raw, with_ctx};
use crate::{
    BodyWithSourceMap, Expr, ForEachOp, FunctionLoc, JavaFieldInitLowering, Literal, LiteralKind,
    MISSING_NAME, Pat, ScopeKind, Stmt, function_body, validate_body,
};

fn with_java_method(
    source: &str,
    method_name: &str,
    check: impl for<'db> FnOnce(&'db dyn vlie_salsa::Db, FunctionLoc<'db>, &BodyWithSourceMap<'db>),
) {
    let mut db = TestDb::new();
    let (sf, file_id) = db.add_java(source);
    db.seal_workspace();
    let db = db.db();
    let tree = vlie_def::queries::item_tree(db, sf);
    let func = tree
        .items
        .iter()
        .enumerate()
        .find_map(|(top_idx, item)| {
            let vlie_def::Item::Class(class) = item else {
                return None;
            };
            class
                .members
                .iter()
                .enumerate()
                .find_map(|(member_idx, member)| {
                    let is_match = matches!(
                        member,
                        vlie_def::MemberItem::Method(m) if m.name.as_str() == method_name
                    );
                    is_match.then(|| {
                        FunctionLoc::of_member(
                            db,
                            file_id,
                            vlie_def::ItemLoc::top_level(top_idx as u32),
                            member_idx as u32,
                        )
                    })
                })
        })
        .expect("target Java method");
    let body = function_body(db, func);
    let violations = validate_body(&body.body);
    assert!(violations.is_empty(), "body violations: {violations:?}");
    check(db, func, &body);
}

#[test]
fn annotated_flat_twr_and_trailing_array_dims() {
    with_java_method(
        "class C { void f() throws Exception { try (AutoCloseable r[] = null) {} } }",
        "f",
        |_, _, lowered| {
            let has_array_resource = lowered.body.stmts.iter().any(|(_, stmt)| {
                matches!(
                    stmt,
                    Stmt::Let {
                        type_ref: Some(TypeRef::Array { .. }),
                        ..
                    }
                )
            });
            assert!(
                has_array_resource,
                "try-with-resources must preserve trailing declarator array dimensions"
            );
        },
    );

    // Synthetic flat TWR `LOCAL_VAR_DECL` (without `DECLARATOR`) carrying a
    // direct `ANNOTATION` child before the initializer literal.
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::TRY_STMT));
    b.token(raw(SyntaxKind::TRY_KW), "try");
    b.start_node(raw(SyntaxKind::RESOURCE_LIST));
    b.token(raw(SyntaxKind::L_PAREN), "(");
    b.start_node(raw(SyntaxKind::LOCAL_VAR_DECL));
    b.start_node(raw(SyntaxKind::ANNOTATION));
    b.token(raw(SyntaxKind::AT), "@");
    b.start_node(raw(SyntaxKind::NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "A");
    b.finish_node();
    b.finish_node();
    b.start_node(raw(SyntaxKind::CLASS_TYPE));
    b.start_node(raw(SyntaxKind::NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "R");
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::IDENT), "r");
    b.token(raw(SyntaxKind::EQ), "=");
    b.start_node(raw(SyntaxKind::LITERAL_EXPR));
    b.token(raw(SyntaxKind::INT_LITERAL), "7");
    b.finish_node();
    b.finish_node(); // LOCAL_VAR_DECL
    b.token(raw(SyntaxKind::R_PAREN), ")");
    b.finish_node(); // RESOURCE_LIST
    b.start_node(raw(SyntaxKind::BLOCK));
    b.token(raw(SyntaxKind::L_BRACE), "{");
    b.token(raw(SyntaxKind::R_BRACE), "}");
    b.finish_node();
    b.finish_node(); // TRY_STMT
    let node = SyntaxNode::new_root(b.finish());

    with_ctx(|ctx| {
        let _ = run_stmt_or_expr(ctx, &node);
        let init = ctx
            .stmts
            .iter()
            .find_map(|(_, stmt)| match stmt {
                Stmt::Let {
                    initializer: Some(init),
                    type_ref: Some(_),
                    ..
                } => Some(*init),
                _ => None,
            })
            .expect("flat TWR resource declaration");
        assert!(
            matches!(
                ctx.exprs[init],
                Expr::Literal(Literal {
                    kind: LiteralKind::Int(7)
                })
            ),
            "annotation child must be skipped in flat TWR initializer search"
        );
    });
}

#[test]
fn annotated_record_pattern_preserves_type() {
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::INSTANCEOF_EXPR));
    b.start_node(raw(SyntaxKind::NAME_EXPR));
    b.start_node(raw(SyntaxKind::NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "o");
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::INSTANCEOF_KW), "instanceof");
    b.start_node(raw(SyntaxKind::RECORD_PATTERN));
    b.start_node(raw(SyntaxKind::ANNOTATION));
    b.token(raw(SyntaxKind::AT), "@");
    b.start_node(raw(SyntaxKind::NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "A");
    b.finish_node();
    b.finish_node();
    b.start_node(raw(SyntaxKind::CLASS_TYPE));
    b.start_node(raw(SyntaxKind::NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "R");
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::L_PAREN), "(");
    b.start_node(raw(SyntaxKind::TYPE_PATTERN));
    b.start_node(raw(SyntaxKind::PRIMITIVE_TYPE));
    b.token(raw(SyntaxKind::INT_KW), "int");
    b.finish_node();
    b.start_node(raw(SyntaxKind::NAME));
    b.token(raw(SyntaxKind::IDENT), "x");
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::R_PAREN), ")");
    b.finish_node(); // RECORD_PATTERN
    b.finish_node(); // INSTANCEOF_EXPR
    let node = SyntaxNode::new_root(b.finish());

    with_ctx(|ctx| {
        let root = run_stmt_or_expr(ctx, &node);
        let Expr::TypeCheck {
            ref target_type,
            pattern: Some(pat),
            ..
        } = ctx.exprs[root]
        else {
            panic!("expected Expr::TypeCheck with record pattern");
        };
        assert!(
            matches!(target_type.unannotated(), TypeRef::Named { name, .. } if name.as_str() == "R"),
            "unexpected target_type: {target_type:?}"
        );
        let Pat::Destructure {
            type_ref: Some(ref pat_type),
            ..
        } = ctx.pats[pat]
        else {
            panic!("expected Pat::Destructure");
        };
        assert!(
            matches!(pat_type.unannotated(), TypeRef::Named { name, .. } if name.as_str() == "R"),
            "unexpected pat_type: {pat_type:?}"
        );
    });
}

#[test]
fn malformed_for_without_body_keeps_update_in_step() {
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::FOR_STMT));
    b.token(raw(SyntaxKind::FOR_KW), "for");
    b.token(raw(SyntaxKind::L_PAREN), "(");
    b.start_node(raw(SyntaxKind::LOCAL_VAR_DECL));
    b.start_node(raw(SyntaxKind::PRIMITIVE_TYPE));
    b.token(raw(SyntaxKind::INT_KW), "int");
    b.finish_node();
    b.start_node(raw(SyntaxKind::DECLARATOR));
    b.start_node(raw(SyntaxKind::NAME));
    b.token(raw(SyntaxKind::IDENT), "i");
    b.finish_node();
    b.token(raw(SyntaxKind::EQ), "=");
    b.start_node(raw(SyntaxKind::LITERAL_EXPR));
    b.token(raw(SyntaxKind::INT_LITERAL), "0");
    b.finish_node();
    b.finish_node();
    b.finish_node(); // LOCAL_VAR_DECL
    b.token(raw(SyntaxKind::SEMICOLON), ";");
    b.start_node(raw(SyntaxKind::BINARY_EXPR));
    b.start_node(raw(SyntaxKind::NAME_EXPR));
    b.start_node(raw(SyntaxKind::NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "i");
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::LT), "<");
    b.start_node(raw(SyntaxKind::LITERAL_EXPR));
    b.token(raw(SyntaxKind::INT_LITERAL), "10");
    b.finish_node();
    b.finish_node(); // BINARY_EXPR
    b.token(raw(SyntaxKind::SEMICOLON), ";");
    b.start_node(raw(SyntaxKind::POSTFIX_EXPR));
    b.start_node(raw(SyntaxKind::NAME_EXPR));
    b.start_node(raw(SyntaxKind::NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "i");
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::PLUS_PLUS), "++");
    b.finish_node(); // POSTFIX_EXPR
    b.token(raw(SyntaxKind::R_PAREN), ")");
    b.finish_node(); // FOR_STMT (no body node after `)`)
    let node = SyntaxNode::new_root(b.finish());

    with_ctx(|ctx| {
        let _ = run_stmt_or_expr(ctx, &node);
        let (loop_body, step) = ctx
            .exprs
            .iter()
            .find_map(|(_, expr)| match expr {
                Expr::Loop { body, step, .. } => Some((*body, *step)),
                _ => None,
            })
            .expect("expected Expr::Loop");
        let step_block = step.expect("i++ must be lowered as loop step, not loop body");
        let Expr::Block {
            stmts: ref step_stmts,
            ..
        } = ctx.exprs[step_block]
        else {
            panic!("expected step block");
        };
        assert_eq!(step_stmts.len(), 1);
        let Stmt::Expr(update_expr) = ctx.stmts[step_stmts[0]] else {
            panic!("expected update expr stmt");
        };
        assert!(matches!(
            ctx.exprs[update_expr],
            Expr::PostIncrement { .. }
        ));
        assert!(ctx.for_update_exprs.contains(&update_expr));
        let Expr::Block {
            stmts: ref body_stmts,
            ..
        } = ctx.exprs[loop_body]
        else {
            panic!("expected loop body block");
        };
        let Stmt::Expr(missing_body) = ctx.stmts[*body_stmts.last().unwrap()] else {
            panic!("expected trailing body stmt");
        };
        assert!(matches!(ctx.exprs[missing_body], Expr::Missing));
    });
}

#[test]
fn for_each_scope_and_mutability() {
    with_java_method(
        "class C { void f(int[] xs) { for (int x : xs) {} for (final int y : xs) {} } }",
        "f",
        |_, _, lowered| {
            let mut found_x = false;
            let mut found_y = false;
            for (stmt_id, stmt) in lowered.body.stmts.iter() {
                let Stmt::Let {
                    pat, is_mutable, ..
                } = stmt
                else {
                    continue;
                };
                let Pat::Bind { binding, .. } = lowered.body.pats[*pat] else {
                    continue;
                };
                let name = lowered.body.bindings[binding].name.as_str();
                if name == "x" {
                    found_x = true;
                    assert!(*is_mutable, "non-final for-each Let must be mutable");
                    let scope = lowered.scopes.stmt_scopes[&stmt_id];
                    assert_eq!(
                        lowered.scopes.get(scope).unwrap().kind,
                        ScopeKind::For,
                        "for-each Let must live in ScopeKind::For"
                    );
                } else if name == "y" {
                    found_y = true;
                    assert!(!*is_mutable, "final for-each Let must be immutable");
                }
            }
            assert!(found_x && found_y);

            for (expr_id, expr) in lowered.body.exprs.iter() {
                if matches!(
                    expr,
                    Expr::ForEach {
                        op: ForEachOp::HasNext | ForEachOp::Next,
                        ..
                    } | Expr::Loop { .. }
                ) {
                    let scope = lowered.scopes.scope_of(expr_id);
                    assert_eq!(
                        lowered.scopes.get(scope).unwrap().kind,
                        ScopeKind::For,
                        "for-each loop machinery must live in ScopeKind::For"
                    );
                }
            }
        },
    );
}

#[test]
fn for_update_lambda_body_not_in_for_update_exprs() {
    with_java_method(
        "class C { void run(Runnable r) {} void f() { \
         for (int i = 0; i < 1; run(() -> { int x = 1; })) {} } }",
        "f",
        |_, _, lowered| {
            let lambda_body = lowered
                .body
                .exprs
                .iter()
                .find_map(|(_, expr)| match expr {
                    Expr::Lambda { body, .. } => Some(*body),
                    _ => None,
                })
                .expect("lambda in for-update");
            assert!(
                !lowered.body.for_update_exprs.contains(&lambda_body),
                "lambda body inside for-update must not be exempt in for_update_exprs"
            );
            let run_call = lowered
                .body
                .exprs
                .iter()
                .find_map(|(id, expr)| match expr {
                    Expr::Call { method_name, .. } if method_name == "run" => Some(id),
                    _ => None,
                })
                .expect("top-level run() call");
            assert!(lowered.body.for_update_exprs.contains(&run_call));
            assert_eq!(lowered.body.for_update_exprs.iter().count(), 1);
        },
    );
}

#[test]
fn malformed_empty_case_lowers_to_missing_pattern() {
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::SWITCH_STMT));
    b.token(raw(SyntaxKind::SWITCH_KW), "switch");
    b.token(raw(SyntaxKind::L_PAREN), "(");
    b.start_node(raw(SyntaxKind::NAME_EXPR));
    b.start_node(raw(SyntaxKind::NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "x");
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::R_PAREN), ")");
    b.start_node(raw(SyntaxKind::SWITCH_BODY));
    b.token(raw(SyntaxKind::L_BRACE), "{");
    b.start_node(raw(SyntaxKind::SWITCH_CASE));
    b.token(raw(SyntaxKind::CASE_KW), "case");
    b.token(raw(SyntaxKind::COLON), ":");
    b.start_node(raw(SyntaxKind::BREAK_STMT));
    b.token(raw(SyntaxKind::BREAK_KW), "break");
    b.token(raw(SyntaxKind::SEMICOLON), ";");
    b.finish_node();
    b.finish_node(); // SWITCH_CASE
    b.token(raw(SyntaxKind::R_BRACE), "}");
    b.finish_node(); // SWITCH_BODY
    b.finish_node(); // SWITCH_STMT
    let node = SyntaxNode::new_root(b.finish());

    with_ctx(|ctx| {
        let root = run_stmt_or_expr(ctx, &node);
        let Expr::Match { ref arms, .. } = ctx.exprs[root] else {
            panic!("expected Expr::Match");
        };
        assert_eq!(arms.len(), 1);
        assert!(
            matches!(ctx.pats[arms[0].pat], Pat::Missing),
            "malformed empty `case :` must lower to Pat::Missing, not Pat::Wild"
        );
        assert!(
            matches!(ctx.source_map.pat_map_back.get(arms[0].pat), Some(Some(_))),
            "Pat::Missing must carry a CstPtr"
        );
    });
}

#[test]
fn annotated_method_ref_qualifier_site_skips_annotation() {
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::METHOD_REF_EXPR));
    b.start_node(raw(SyntaxKind::ANNOTATION));
    b.token(raw(SyntaxKind::AT), "@");
    b.start_node(raw(SyntaxKind::NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "A");
    b.finish_node();
    b.finish_node();
    b.start_node(raw(SyntaxKind::CLASS_TYPE));
    b.start_node(raw(SyntaxKind::NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "Foo");
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::COLON_COLON), "::");
    b.start_node(raw(SyntaxKind::NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "bar");
    b.finish_node();
    b.finish_node();
    let root = SyntaxNode::new_root(b.finish());
    let foo_range = root
        .children()
        .find(|c| c.kind() == SyntaxKind::CLASS_TYPE)
        .expect("CLASS_TYPE qualifier")
        .text_range();

    let mut db = TestDb::new();
    let (_, file_id) = db.add_java("class C { void f() {} }");
    let func = FunctionLoc::of_member(db.db(), file_id, vlie_def::ItemLoc::top_level(0), 0);
    let mut ctx = crate::lower::LoweringCtx::new(db.db(), func);
    let id = run_stmt_or_expr(&mut ctx, &root);
    let lowered = ctx.finish(Box::new([]), Some(id));
    let sites = crate::lower::lower_java::sites::record(
        &lowered.body,
        &lowered.source_map,
        &root,
        text_size::TextSize::from(0),
    );
    let qual = sites
        .method_refs
        .get(&id)
        .and_then(|site| site.qualifier)
        .expect("qualifier site");
    assert_eq!(qual.range_in_body(), foo_range);
}

#[test]
fn missing_method_ref_name_uses_missing_name() {
    with_java_method(
        "class C { void f() { Object a = Foo::; Object b = Foo::new; } }",
        "f",
        |_, _, lowered| {
            let names: Vec<&str> = lowered
                .body
                .exprs
                .iter()
                .filter_map(|(_, expr)| match expr {
                    Expr::MethodRef { method_name, .. } => Some(method_name.as_str()),
                    _ => None,
                })
                .collect();
            assert_eq!(names, [MISSING_NAME, "new"]);
        },
    );
}

#[test]
fn colon_switch_reparents_later_pattern_scope_under_earlier_local() {
    with_java_method(
        "class C { void f(Object o) { switch (o) { case Integer i: int x = 1; break; \
         case String s: break; default: break; } } }",
        "f",
        |_, _, lowered| {
            let s_binding = lowered
                .body
                .bindings
                .iter()
                .find_map(|(id, b)| (b.name == "s").then_some(id))
                .expect("pattern binding s");
            let s_scope = lowered
                .scopes
                .iter()
                .find_map(|(idx, data)| {
                    (data.kind == ScopeKind::Pattern && data.bindings.contains(&s_binding))
                        .then_some(idx)
                })
                .expect("pattern scope of s");
            let visible_x = lowered.scopes.bindings_named(s_scope, "x").next();
            assert!(
                visible_x.is_some(),
                "earlier switch group local `x` must be visible in later case label scope"
            );
        },
    );
}

#[test]
fn local_class_inits_covers_switch_nested_and_enum_constant() {
    let source = "\
class Outer {
    void m(int k) {
        switch (k) {
            case 1:
                class InSwitch { final int a; }
                break;
        }
        class Local {
            class NestedInLocal { final int b; }
        }
        Object anon = new Object() {
            class NestedInAnon { final int c; }
        };
    }
}
enum E {
    ONE { final int d; };
}
";
    let mut db = TestDb::new();
    let (sf, _) = db.add_java(source);
    db.seal_workspace();
    let lowering = JavaFieldInitLowering::new(db.db(), sf).expect("Java file");
    let mut field_names: Vec<&str> = lowering
        .local_class_inits()
        .into_iter()
        .flat_map(|(_, _, init)| {
            init.fields
                .iter()
                .map(|&(_, range)| &source[usize::from(range.start())..usize::from(range.end())])
                .collect::<Vec<_>>()
        })
        .collect();
    field_names.sort_unstable();
    assert_eq!(field_names, ["a", "b", "c", "d"]);
}
