// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::fixtures::{class, context};
use vlie_hir_queries::Expr;
use vlie_inference_member_attribution::delegate_receiver_constraints::*;
use vlie_test_mocks::TestDb;
use vlie_type_model::{InferTy, PrimitiveType, Type, TypeKind};

#[test]
fn delegate_receiver_probes_recorded_types_before_expression_shape() {
    let (mut fixture, file) = TestDb::single_kotlin("fun f() { 1 }");
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 0, 0);
    let expr = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| matches!(e, Expr::Literal(_)).then_some(id))
        .expect("literal");
    assert!(probe_delegate_receiver_ty(&ctx, expr).is_none());
    let ty = InferTy::Resolved(Type::new_primitive(ctx.db, PrimitiveType::Int));
    ctx.in_progress.record_expr(expr, ty.clone());
    assert_eq!(probe_delegate_receiver_ty(&ctx, expr), Some(ty));
}

#[test]
fn this_ref_prefers_extension_over_dispatch_receiver() {
    let (mut fixture, file) =
        TestDb::single_kotlin("class Ext\nclass Outer { fun Ext.f() {} }\nfun top() {}");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 1, 0);
    assert!(
        matches!(this_ref_type(&ctx).unwrap().kind(ctx.db), TypeKind::Applied {base,..} if *base == class(ctx.db, "Ext"))
    );
    let top = context(fixture.db(), file, 2, 0);
    assert!(this_ref_type(&top).is_none());
}

#[test]
fn non_delegate_expression_does_not_record_constraint_pairs() {
    let (mut fixture, file) = TestDb::single_kotlin("fun f() { 1 }");
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 0, 0);
    let expr = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| matches!(e, Expr::Literal(_)).then_some(id))
        .expect("literal");
    let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
    let long = Type::new_primitive(ctx.db, PrimitiveType::Long);
    record_delegate_constraints(&mut ctx, expr, vec![(int, long)]);
    assert!(ctx.delegate_constraints.is_empty());
}

#[test]
fn delegate_receiver_probe_reads_local_binding_this_and_type_name() {
    use crate::fixtures::applied;
    let (mut fixture, file) = TestDb::single_kotlin(
        "object Provider\nobject Shadow\nclass Owner { fun f(x: Owner, Shadow: Owner) { x; this; Provider; Shadow; absent } }",
    );
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 2, 0);
    let owner = applied(ctx.db, class(ctx.db, "Owner"), vec![]);
    let provider = class(ctx.db, "Provider");
    for name in ["x", "Shadow"] {
        let local = ctx
            .bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, expr)| match expr {
                Expr::Path(path) if path.segments.last().is_some_and(|s| s == name) => Some(id),
                _ => None,
            })
            .expect("local read path");
        let binding = ctx
            .bwsm
            .body
            .bindings
            .iter()
            .find_map(|(id, binding)| (binding.name == name).then_some(id))
            .expect("local binding");
        assert!(probe_delegate_receiver_ty(&ctx, local).is_none());
        ctx.binding_types.insert(binding, InferTy::Resolved(owner));
        assert_eq!(
            probe_delegate_receiver_ty(&ctx, local),
            Some(InferTy::Resolved(owner))
        );
    }
    let this = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::This { .. }).then_some(id))
        .expect("this");
    assert_eq!(
        probe_delegate_receiver_ty(&ctx, this),
        Some(InferTy::Resolved(owner))
    );
    let path = |name: &str| {
        ctx.bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, expr)| match expr {
                Expr::Path(path) if path.segments.last().is_some_and(|s| s == name) => Some(id),
                _ => None,
            })
            .expect("name")
    };
    assert!(
        matches!(probe_delegate_receiver_ty(&ctx, path("Provider")), Some(InferTy::Resolved(t)) if matches!(t.kind(ctx.db), TypeKind::Applied {base,..} if *base == provider))
    );
    assert!(probe_delegate_receiver_ty(&ctx, path("absent")).is_none());
    assert_eq!(this_ref_type(&ctx), Some(owner));
}

#[test]
fn delegate_factory_call_shares_postponed_receiver_constraints() {
    use vlie_type_model::{InferVarFlavour, Nullability};
    let (mut fixture, file) = TestDb::single_kotlin("fun f() { factory() }");
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 0, 0);
    let call = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| matches!(e, Expr::Call { .. }).then_some(id))
        .unwrap();
    let id = ctx.pcla.variable(call, 0);
    let unresolved = Type::new(
        ctx.db,
        TypeKind::InferVar {
            id,
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
    record_delegate_constraints(&mut ctx, call, vec![(unresolved, int)]);
    assert!(ctx.pcla.bounds(id).next().is_none());
    ctx.in_progress
        .record_expr(call, InferTy::Resolved(unresolved));
    record_delegate_constraints(&mut ctx, call, vec![(unresolved, int)]);
    assert!(ctx.pcla.bounds(id).any(|bound| bound.ty == int));
}

#[test]
fn delegate_receiver_probe_reads_captured_local_from_declaring_body() {
    use crate::fixtures::applied;
    use std::sync::Arc;
    use vlie_inference_context::context::{InferenceContext, LivePclaFrame};
    let (mut fixture, file) = TestDb::single_kotlin(
        "class Provider\nfun outer(provider: Provider) { class Local { fun f() { provider } } }",
    );
    fixture.seal_workspace();
    let outer = context(fixture.db(), file, 1, 0);
    let binding = outer
        .bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, binding)| (binding.name == "provider").then_some(id))
        .expect("outer parameter");
    let local = vlie_hir_queries::local_class_type_id(outer.db, &outer.bwsm.body, outer.func, 0)
        .expect("local class");
    let method = vlie_hir_queries::inner_member_function(outer.db, local, 0).expect("local method");
    let mut ctx = InferenceContext::new(
        outer.db,
        method,
        vlie_hir_queries::function_body(outer.db, method),
        vlie_name_resolution::file_import_map(outer.db, file),
    );
    let provider = applied(ctx.db, class(ctx.db, "Provider"), vec![]);
    ctx.live_pcla_ancestors.insert(
        outer.func,
        Arc::new(LivePclaFrame {
            bindings: [(binding, provider)].into_iter().collect(),
            receivers: Default::default(),
            class: vlie_hir_queries::InnerClass::Local(0),
            facts: Default::default(),
            aliases: Default::default(),
            implicit_params: None,
        }),
    );
    let expr = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::Path(path) if path.segments.last().is_some_and(|s| s == "provider") => Some(id),
            _ => None,
        })
        .expect("captured path");
    assert_eq!(
        probe_delegate_receiver_ty(&ctx, expr),
        Some(InferTy::Resolved(provider))
    );
}

#[test]
fn delegate_receiver_probe_preserves_member_and_top_level_values_shadowing_classifiers() {
    use crate::fixtures::applied;
    use vlie_inference_member_attribution::member_access_and_type_resolution::path_candidates;
    use vlie_name_resolution::ResolvedName;
    let (mut fixture, file) = TestDb::single_kotlin(
        "object Shadow\nclass Actual\nclass Owner { val Shadow: Actual = Actual(); fun f() { Shadow; Factory } }\nclass Factory\nval Factory: Actual = Actual()",
    );
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 2, 1);
    let actual = applied(ctx.db, class(ctx.db, "Actual"), vec![]);
    for name in ["Shadow", "Factory"] {
        let expr = ctx
            .bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, expr)| match expr {
                Expr::Path(path) if path.segments.last().is_some_and(|s| s == name) => Some(id),
                _ => None,
            })
            .expect("property read");
        let scope = ctx.bwsm.scopes.scope_of(expr);
        assert!(
            matches!(
                path_candidates(&ctx, scope, name).first(),
                Some(ResolvedName::Member { .. })
            ),
            "{name} resolves as a property"
        );
        assert!(
            probe_delegate_receiver_ty(&ctx, expr).is_none(),
            "{name} cannot be probed as a classifier"
        );
        ctx.in_progress.record_expr(expr, InferTy::Resolved(actual));
        assert_eq!(
            probe_delegate_receiver_ty(&ctx, expr),
            Some(InferTy::Resolved(actual)),
            "{name} preserves attributed receiver type"
        );
    }
}
