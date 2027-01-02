// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_queries::{Expr, FunctionLoc};
use vlie_inference_context::context::InferenceContext;
use vlie_inference_receiver_lookup::receiver_scope::*;
use vlie_test_mocks::TestDb;

#[test]
fn this_at_outer_does_not_resolve_inside_non_inner_nested_class() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_kotlin(
        "class Outer {
                class Nested {
                    fun f() { this@Outer }
                }
                inner class Inner {
                    fun g() { this@Outer }
                }
            }",
    );
    db.seal_workspace();
    let db = db.db();
    let sf = db.lookup_file(file_id).expect("source file");
    let imports = vlie_name_resolution::file_import_map(db, sf);

    let nested_loc = vlie_declaration_types::ItemLoc::top_level(0).nested(0);
    let nested_fn = FunctionLoc::of_member(db, file_id, nested_loc, 0);
    let nested_body = vlie_hir_queries::function_body(db, nested_fn);
    let nested_this = nested_body
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::This { .. }).then_some(id))
        .expect("this@Outer in Nested");
    let nested_ctx = InferenceContext::new(db, nested_fn, nested_body, imports.clone());
    assert!(
        kotlin_this(&nested_ctx, nested_this, Some("Outer")).is_none(),
        "this@Outer must not resolve inside a non-inner nested class"
    );

    let inner_loc = vlie_declaration_types::ItemLoc::top_level(0).nested(1);
    let inner_fn = FunctionLoc::of_member(db, file_id, inner_loc, 0);
    let inner_body = vlie_hir_queries::function_body(db, inner_fn);
    let inner_this = inner_body
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::This { .. }).then_some(id))
        .expect("this@Outer in Inner");
    let inner_ctx = InferenceContext::new(db, inner_fn, inner_body, imports);
    assert!(
        kotlin_this(&inner_ctx, inner_this, Some("Outer")).is_some(),
        "this@Outer must resolve inside an inner class"
    );
}

#[test]
fn plain_class_super_falls_back_to_any_and_top_level_super_is_absent() {
    use crate::fixture::{context, kotlin};
    use vlie_salsa::WellKnownType;
    use vlie_type_model::TypeKind;
    let (fixture, file) = kotlin("class Plain { fun f() = super.toString() }\nfun g() {} ");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let super_expr = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find(|(_, expr)| matches!(expr, Expr::Super { .. }))
        .unwrap()
        .0;
    let ty = kotlin_super(&ctx, super_expr, None, None).expect("implicit superclass");
    assert!(
        matches!(ty.kind(db), TypeKind::Applied { base, .. } if base.is(db, WellKnownType::KotlinAny))
    );
    let top = context(db, file, 1, 0);
    assert!(kotlin_super(&top, super_expr, None, None).is_none());
}

#[test]
fn kotlin_class_qualifier_is_distinct_from_singleton_value() {
    use crate::fixture::{applied, context, kotlin};
    use vlie_declaration_index::resolve_type_id;
    let (fixture, file) = kotlin(
        "class C { companion object }\nobject Singleton\nfun f() { C.toString(); Singleton.toString() }",
    );
    let db = fixture.db();
    let mut ctx = context(db, file, 2, 0);
    let class = resolve_type_id(db, "", "C").unwrap();
    let singleton = resolve_type_id(db, "", "Singleton").unwrap();
    let mut calls: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| match expr {
            Expr::Call {
                receiver: Some(receiver),
                ..
            } => Some((id, *receiver)),
            _ => None,
        })
        .collect();
    calls.sort_by_key(|(_, receiver)| ctx.expr_range(*receiver).start());
    assert_eq!(calls.len(), 2);
    let (first_call, first_receiver) = calls[0];
    let (second_call, second_receiver) = calls[1];
    assert_eq!(class_qualifier(&ctx, first_receiver), None);
    ctx.in_progress.record_type_name(first_receiver, class);
    ctx.in_progress.record_type_name(second_receiver, singleton);
    assert_eq!(class_qualifier(&ctx, first_receiver), Some(class));
    assert_eq!(class_qualifier(&ctx, second_receiver), None);
    assert_eq!(
        call_class_qualifier(&ctx, first_call, applied(db, class, &[])),
        Some(class)
    );
    assert_eq!(
        call_class_qualifier(&ctx, first_call, applied(db, singleton, &[])),
        None
    );
    assert_eq!(
        call_class_qualifier(&ctx, second_call, applied(db, singleton, &[])),
        None
    );
    assert!(companion_value(&ctx, class).is_some());
    assert!(companion_value(&ctx, singleton).is_none());
}

#[test]
fn enclosing_receiver_lists_stop_instance_at_nested_class_but_keep_companion() {
    use crate::fixture::kotlin;
    use vlie_declaration_types::ItemLoc;
    use vlie_type_model::TypeKind;
    let (fixture, file) = kotlin(
        "class Outer { companion object; class Nested { fun f() {} }; inner class Inner { fun g() {} } }",
    );
    let db = fixture.db();
    let sf = db.lookup_file(file).unwrap();
    let imports = vlie_name_resolution::file_import_map(db, sf);
    let nested_owner = ItemLoc::top_level(0).nested(1);
    let nested = FunctionLoc::of_member(db, file, nested_owner, 0);
    let inner_owner = ItemLoc::top_level(0).nested(2);
    let inner = FunctionLoc::of_member(db, file, inner_owner, 0);
    let nested = InferenceContext::new(
        db,
        nested,
        vlie_hir_queries::function_body(db, nested),
        imports.clone(),
    );
    let inner = InferenceContext::new(
        db,
        inner,
        vlie_hir_queries::function_body(db, inner),
        imports,
    );
    let names = |types: Vec<vlie_type_model::Type<'_>>| {
        types
            .iter()
            .filter_map(|ty| match ty.kind(db) {
                TypeKind::Applied { base, .. } => Some(base.fqn(db).display()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        names(kotlin_enclosing_class_and_companion_receivers(&nested)),
        vec!["Outer.Nested", "Outer.Companion"]
    );
    assert_eq!(
        names(kotlin_enclosing_class_and_companion_receivers(&inner)),
        vec!["Outer.Inner", "Outer", "Outer.Companion"]
    );
}

#[test]
fn super_selection_prefers_single_implementation_and_reports_ambiguity_as_error() {
    use crate::fixture::{applied, context, kotlin};
    use vlie_type_model::{InferTy, Nullability, Type, TypeKind};
    let (fixture, file) = kotlin(
        "interface A { fun common() {}; fun onlyA() {} }\ninterface B { fun common() {} }\nclass C: A,B { override fun common() {} ; fun f() { super.onlyA() } }",
    );
    let db = fixture.db();
    let mut ctx = context(db, file, 2, 1);
    let receiver = crate::fixture::exprs(&ctx, |e| matches!(e, Expr::Super { .. }))[0];
    let a = applied(
        db,
        vlie_declaration_index::resolve_type_id(db, "", "A").unwrap(),
        &[],
    );
    let b = applied(
        db,
        vlie_declaration_index::resolve_type_id(db, "", "B").unwrap(),
        &[],
    );
    let both = Type::new(
        db,
        TypeKind::Intersection(Box::new([a, b])),
        Nullability::NotNull,
    );
    ctx.in_progress
        .expr_tys
        .insert(receiver, InferTy::Resolved(both));
    select_super(&mut ctx, receiver, "onlyA", Some(0));
    assert_eq!(ctx.expr_ty(receiver), InferTy::Resolved(a));
    ctx.in_progress
        .expr_tys
        .insert(receiver, InferTy::Resolved(both));
    select_super(&mut ctx, receiver, "common", Some(0));
    assert!(
        matches!(ctx.expr_ty(receiver),InferTy::Resolved(t) if matches!(t.kind(db),TypeKind::Error))
    );
    ctx.in_progress
        .expr_tys
        .insert(receiver, InferTy::Resolved(both));
    select_super(&mut ctx, receiver, "missing", Some(0));
    assert_eq!(ctx.expr_ty(receiver), InferTy::Resolved(a));
}

#[test]
fn dispatch_companion_and_member_scope_preserve_instance_receiver_rules() {
    use crate::fixture::{applied, context, kotlin};
    use vlie_declaration_types::FieldScope;
    use vlie_type_model::TypeKind;
    let (fixture, file) = kotlin(
        "open class A { companion object }\nclass B: A() { companion object; fun f() {} }\nfun top() {}",
    );
    let db = fixture.db();
    let ctx = context(db, file, 1, 1);
    let id = |name| vlie_declaration_index::resolve_type_id(db, "", name).unwrap();
    let b = applied(db, id("B"), &[]);
    let names = |types: Vec<_>| {
        types
            .iter()
            .filter_map(|ty: &vlie_type_model::Type<'_>| match ty.kind(db) {
                TypeKind::Applied { base, .. } => Some(base.fqn(db).display()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        names(kotlin_enclosing_class_and_companion_receivers(&ctx)),
        vec!["B", "B.Companion", "A.Companion"]
    );
    for comp in kotlin_enclosing_class_and_companion_receivers(&ctx)
        .into_iter()
        .skip(1)
    {
        assert_eq!(
            narrow_field_scope(&ctx, comp, FieldScope::StaticOnly),
            FieldScope::InstanceOnly
        );
    }
    assert_eq!(
        narrow_field_scope(&ctx, b, FieldScope::StaticOnly),
        FieldScope::StaticOnly
    );
    assert!(
        body_receivers(&ctx)
            .iter()
            .any(|ty| matches!(ty.kind(db),TypeKind::Applied{base,..} if *base==id("B")))
    );
    let top = context(db, file, 2, 0);
    assert!(kotlin_enclosing_class_and_companion_receivers(&top).is_empty());
    assert!(body_receivers(&top).is_empty());
    assert!(receivers_around_class(&top).is_empty());
}

#[test]
fn member_class_selection_reads_kotlin_upper_bounds_and_java_intersection_components() {
    use crate::fixture::{applied, context, java, kotlin};
    use vlie_type_model::{Nullability, Type, TypeKind};
    let (fixture, file) = kotlin("open class A\nclass B:A()\nclass C\nfun f() {}");
    let db = fixture.db();
    let ctx = context(db, file, 3, 0);
    let id = |name| vlie_declaration_index::resolve_type_id(db, "", name).unwrap();
    let b = applied(db, id("B"), &[]);
    let c = applied(db, id("C"), &[]);
    let parts = Type::new(
        db,
        TypeKind::Intersection(Box::new([b, c])),
        Nullability::NotNull,
    );
    assert_eq!(member_classes(&ctx, parts), vec![b, c]);
    assert_eq!(class_with_members_of(&ctx, parts, id("A")), Some(b));
    assert_eq!(class_with_members_of(&ctx, c, id("A")), None);
    let (fixture, file) = java("class A {} class B {} class X { void f() {} }");
    let db = fixture.db();
    let ctx = context(db, file, 2, 0);
    let ty = |name| {
        applied(
            db,
            vlie_declaration_index::resolve_type_id(db, "", name).unwrap(),
            &[],
        )
    };
    let parts = Type::new(
        db,
        TypeKind::Intersection(Box::new([ty("A"), ty("B")])),
        Nullability::NotNull,
    );
    assert_eq!(member_classes(&ctx, parts), vec![ty("A"), ty("B")]);
}

#[test]
fn generic_owner_checks_outer_class_parameters() {
    use crate::fixture::{context, kotlin};
    use vlie_name_resolution::ResolvedName;
    let (fixture, file) = kotlin(
        "class Outer<T>{ inner class Inner { fun f() {} } }\nclass Plain { fun g() {} }\nfun top() {}",
    );
    let db = fixture.db();
    let ctx = context(db, file, 2, 0);
    let outer = vlie_declaration_index::resolve_type_id(db, "", "Outer").unwrap();
    let inner =
        vlie_declaration_index::declared_nested_type_id_in(db, ctx.view, outer, "Inner").unwrap();
    let plain = vlie_declaration_index::resolve_type_id(db, "", "Plain").unwrap();
    assert_eq!(
        generic_owner(
            &ctx,
            &ResolvedName::Member {
                owner: inner,
                member_index: 0
            }
        ),
        Some(inner)
    );
    assert_eq!(
        generic_owner(
            &ctx,
            &ResolvedName::Extension {
                receiver: outer,
                member_index: 0
            }
        ),
        Some(outer)
    );
    assert_eq!(
        generic_owner(
            &ctx,
            &ResolvedName::Member {
                owner: plain,
                member_index: 0
            }
        ),
        None
    );
    assert_eq!(
        generic_owner(
            &ctx,
            &ResolvedName::TopLevelFn {
                file,
                item_index: 2
            }
        ),
        None
    );
}

#[test]
fn extension_receiver_labels_and_identity_are_retained_without_type_provider() {
    use crate::fixture::{context, kotlin};
    use vlie_hir_queries::PropertyReceiver;
    let (fixture, file) = kotlin("class R\nfun R.ext() { this }\nfun plain() {}");
    let db = fixture.db();
    let ctx = context(db, file, 1, 0);
    let expr = crate::fixture::exprs(&ctx, |e| matches!(e, Expr::This { .. }))[0];
    let extension = declared_extension(&ctx).unwrap();
    assert_eq!(extension.id, PropertyReceiver::Extension(ctx.func));
    assert_eq!(extension_type(&ctx, Some("ext")), Some(extension.ty));
    assert_eq!(extension_type(&ctx, None), Some(extension.ty));
    assert_eq!(extension_type(&ctx, Some("wrong")), None);
    assert_eq!(
        kotlin_this(&ctx, expr, None),
        Some((extension.id, extension.ty))
    );
    assert_eq!(
        kotlin_this(&ctx, expr, Some("ext")),
        Some((extension.id, extension.ty))
    );
    assert_eq!(kotlin_this(&ctx, expr, Some("wrong")), None);
    let plain = context(db, file, 2, 0);
    assert!(declared_extension(&plain).is_none());
    assert!(extension_type(&plain, None).is_none());
}

#[test]
fn local_class_extension_receiver_remains_in_own_body() {
    use crate::fixture::{context, kotlin};
    use vlie_hir_queries::{InnerClass, InnerMember, InnerStep, PropertyReceiver};
    let (fixture, file) = kotlin("class R\nfun outer() { class Local { fun R.ext() { this } } }");
    let db = fixture.db();
    let outer = context(db, file, 1, 0);
    let inner_func = outer.func.child(
        db,
        InnerStep {
            class: InnerClass::Local(0),
            member: InnerMember::Method(0),
        },
    );
    let ctx = InferenceContext::new(
        db,
        inner_func,
        vlie_hir_queries::function_body(db, inner_func),
        outer.file_import_map.clone(),
    );
    let expr = crate::fixture::exprs(&ctx, |e| matches!(e, Expr::This { .. }))[0];
    let ty = extension_type(&ctx, None).expect("local extension");
    assert_eq!(extension_type(&ctx, Some("ext")), Some(ty));
    assert_eq!(extension_type(&ctx, Some("other")), None);
    assert_eq!(
        kotlin_this(&ctx, expr, None),
        Some((PropertyReceiver::Extension(inner_func), ty))
    );
    assert_eq!(
        kotlin_this(&ctx, expr, Some("ext")),
        Some((PropertyReceiver::Extension(inner_func), ty))
    );
}

#[test]
fn enclosing_lambda_receivers_are_innermost_first_and_labels_select_identity() {
    use crate::fixture::{applied, context, kotlin};
    use vlie_hir_queries::PropertyReceiver;
    use vlie_inference_context::context::LambdaReceiver;
    let (fixture, file) = kotlin("class R\nfun f() { run outer@ { run inner@ { this } } }");
    let db = fixture.db();
    let mut ctx = context(db, file, 1, 0);
    let expr = crate::fixture::exprs(&ctx, |e| matches!(e, Expr::This { .. }))[0];
    let scope = ctx.bwsm.scopes.expr_scopes[&expr];
    let scopes: Vec<_> = ctx.bwsm.scopes.lambda_scopes(scope).collect();
    let mut lambdas = crate::fixture::exprs(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    lambdas.sort_by_key(|id| ctx.expr_range(*id).start());
    assert_eq!(scopes.len(), 2);
    let ty = applied(
        db,
        vlie_declaration_index::resolve_type_id(db, "", "R").unwrap(),
        &[],
    );
    assert!(
        vlie_inference_receiver_lookup::lexical_receiver_tower::lexical_receivers(&ctx, expr)
            .is_empty()
    );
    for (scope, lambda) in scopes.iter().copied().zip(lambdas.into_iter().rev()) {
        ctx.lambda_receiver_scopes
            .insert(scope, LambdaReceiver { lambda, ty });
    }
    let stack =
        vlie_inference_receiver_lookup::lexical_receiver_tower::lexical_receivers(&ctx, expr);
    assert_eq!(
        stack.iter().map(|receiver| receiver.id).collect::<Vec<_>>(),
        scopes
            .iter()
            .map(|scope| PropertyReceiver::Lambda {
                owner: ctx.func,
                scope: *scope
            })
            .collect::<Vec<_>>()
    );
    assert_eq!(
        kotlin_this(&ctx, expr, None),
        Some((
            PropertyReceiver::Lambda {
                owner: ctx.func,
                scope: scopes[0]
            },
            ty
        ))
    );
    assert_eq!(
        kotlin_this(&ctx, expr, Some("outer")),
        Some((
            PropertyReceiver::Lambda {
                owner: ctx.func,
                scope: scopes[1]
            },
            ty
        ))
    );
}

#[test]
fn implicit_lambda_label_selects_its_receiver() {
    use crate::fixture::{applied, context, exprs, kotlin};
    use vlie_hir_queries::PropertyReceiver;
    use vlie_inference_context::context::LambdaReceiver;
    let (fixture, file) = kotlin("class R\nfun f() { run { this } }");
    let db = fixture.db();
    let mut ctx = context(db, file, 1, 0);
    let expr = exprs(&ctx, |node| matches!(node, Expr::This { .. }))[0];
    let lambda = exprs(&ctx, |node| matches!(node, Expr::Lambda { .. }))[0];
    let scope = ctx
        .bwsm
        .scopes
        .lambda_scopes(ctx.bwsm.scopes.expr_scopes[&expr])
        .next()
        .unwrap();
    let ty = applied(
        db,
        vlie_declaration_index::resolve_type_id(db, "", "R").unwrap(),
        &[],
    );
    ctx.lambda_receiver_scopes
        .insert(scope, LambdaReceiver { lambda, ty });
    assert_eq!(
        ctx.implicit_lambda_labels
            .get(&lambda)
            .map(|name| name.as_str()),
        Some("run")
    );
    assert_eq!(
        kotlin_this(&ctx, expr, Some("run")),
        Some((
            PropertyReceiver::Lambda {
                owner: ctx.func,
                scope
            },
            ty
        ))
    );
    assert_eq!(kotlin_this(&ctx, expr, Some("other")), None);
    ctx.implicit_lambda_labels.remove(&lambda);
    assert_eq!(kotlin_this(&ctx, expr, Some("run")), None);
}
