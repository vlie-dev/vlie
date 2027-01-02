// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{Expr, PropertyReceiver};
use vlie_inference_context::context::LivePclaFrame;
use vlie_inference_contract_attribution_kotlin::narrow_places::CalledOn;
use vlie_inference_flow_attribution::smart_cast_application::{
    apply_local_smartcast, called_value_type, field_smartcast, member_callee_cast,
    member_callee_type, member_smartcast, unmapped_value_can_invoke,
};
use vlie_inference_flow_attribution::smart_cast_invalidation::check_unsafe_implicit_invoke;
use vlie_inference_flow_facts::{NarrowTarget, Narrowing};
use vlie_name_resolution::ResolvedName;
use vlie_test_mocks::{InferenceWalk, TestDb};
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeKind};

use crate::fixture::{binding, context, expr, local, named};

mod receiver_stability;

#[test]
fn local_smartcast_records_the_narrowed_read_and_clears_stale_markers() {
    let (mut fixture, sf) = TestDb::single_kotlin("class C\nfun f(x: C?) = x");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 1);
    let read = ctx.bwsm.body.body_expr.unwrap();
    let owner = ctx.func;
    let x = binding(&ctx, "x");
    let base = named(&ctx, "", "C", Nullability::Nullable);
    let nonnull = named(&ctx, "", "C", Nullability::NotNull);
    ctx.record_lowering_facts = true;
    assert_eq!(
        apply_local_smartcast::<InferenceWalk>(&mut ctx, read, owner, x, base, nonnull),
        nonnull
    );
    assert!(ctx.smart_casts.contains(&read));
    assert_eq!(
        ctx.smart_cast_declared_types.get(&read),
        Some(&(base, nonnull))
    );
    assert!(!ctx.in_progress.pending_local_smartcasts.contains_key(&read));
    assert_eq!(
        apply_local_smartcast::<InferenceWalk>(&mut ctx, read, owner, x, base, base),
        base
    );
    assert!(!ctx.smart_casts.contains(&read));
    assert!(!ctx.smart_cast_declared_types.contains_key(&read));
}

#[test]
fn delegated_local_read_records_deferred_property_stability() {
    let (mut fixture, sf) = TestDb::single_kotlin("fun f(delegate: Any) { val x by delegate; x }");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let binding = binding(&ctx, "x");
    let read = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, _)| (ctx.resolve_local(id) == Some(binding)).then_some(id))
        .expect("delegated read");
    let owner = ctx.func;
    let base = named(&ctx, "kotlin", "String", Nullability::Nullable);
    let narrowed = base.with_top_nullability(db, Nullability::NotNull);
    let target = NarrowTarget::Local(binding);
    ctx.refinements.narrow_target(&target, Narrowing::NotNull);
    assert_eq!(
        apply_local_smartcast::<InferenceWalk>(&mut ctx, read, owner, binding, base, narrowed),
        narrowed
    );
    assert!(!ctx.smart_casts.contains(&read));
    let pending = ctx
        .in_progress
        .unstable_smartcasts
        .get(&read)
        .expect("deferred diagnostic");
    assert_eq!(pending.declared, base);
    assert_eq!(
        pending.report.kind,
        DiagnosticKind::KDelegatedPropertySmartcastImpossible
    );
    assert_eq!(pending.report.range, ctx.expr_diagnostic_range(read));
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn member_stability_is_checked_only_after_a_narrowing_changes_the_read() {
    for (property, stable) in [("val", true), ("var", false)] {
        let source = format!("class C({property} p: String?)\nfun f(x: C) = x.p");
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let db = fixture.db();
        let mut ctx = context(db, sf, 1);
        ctx.record_lowering_facts = true;
        let read = ctx.bwsm.body.body_expr.unwrap();
        let Expr::FieldAccess { receiver, .. } = ctx.bwsm.body.exprs[read] else {
            panic!("field");
        };
        let class = named(&ctx, "", "C", Nullability::NotNull);
        let TypeKind::Applied { base: owner, .. } = class.kind(db) else {
            panic!("class");
        };
        let owner = *owner;
        let member = ctx
            .type_decl(owner)
            .members(db)
            .iter()
            .find(|member| member.name.as_str() == "p")
            .expect("property")
            .member_index;
        crate::fixture::record(&mut ctx, receiver, class);
        let base = named(&ctx, "kotlin", "String", Nullability::Nullable);
        assert_eq!(
            field_smartcast::<InferenceWalk>(&mut ctx, read, receiver, "p", owner, member, base),
            base
        );
        assert!(!ctx.in_progress.unstable_smartcasts.contains_key(&read));
        let target = NarrowTarget::qualified(local(&ctx, "x"), ["p".into()]);
        ctx.refinements.narrow_target(&target, Narrowing::NotNull);
        let nonnull = base.with_top_nullability(db, Nullability::NotNull);
        assert_eq!(
            field_smartcast::<InferenceWalk>(&mut ctx, read, receiver, "p", owner, member, base),
            nonnull
        );
        assert_eq!(ctx.smart_casts.contains(&read), stable);
        assert_eq!(
            ctx.smart_cast_declared_types.get(&read),
            stable.then_some(&(base, nonnull))
        );
        if !stable {
            let pending = ctx
                .in_progress
                .unstable_smartcasts
                .get(&read)
                .expect("deferred diagnostic");
            assert_eq!(pending.declared, base);
            assert_eq!(
                pending.report.kind,
                DiagnosticKind::KMutablePropertySmartcastImpossible
            );
        }
        assert!(ctx.in_progress.diagnostics.is_empty());
        ctx.refinements.clear_target(&target);
        assert_eq!(
            field_smartcast::<InferenceWalk>(&mut ctx, read, receiver, "p", owner, member, base),
            base
        );
        assert!(!ctx.in_progress.unstable_smartcasts.contains_key(&read));
        assert!(!ctx.smart_casts.contains(&read));
        assert!(!ctx.smart_cast_declared_types.contains_key(&read));
    }
}

#[test]
fn non_null_unstable_type_test_keeps_declared_type_until_demand() {
    let (mut fixture, sf) =
        TestDb::single_kotlin("open class A\nclass B: A()\nclass C(var p: A)\nfun f(x: C) = x.p");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 3);
    let read = ctx.bwsm.body.body_expr.unwrap();
    let Expr::FieldAccess { receiver, .. } = ctx.bwsm.body.exprs[read] else {
        panic!("field");
    };
    let class = named(&ctx, "", "C", Nullability::NotNull);
    let TypeKind::Applied { base: owner, .. } = class.kind(db) else {
        panic!("class");
    };
    let owner = *owner;
    let member = ctx
        .type_decl(owner)
        .members(db)
        .iter()
        .find(|member| member.name.as_str() == "p")
        .expect("property")
        .member_index;
    crate::fixture::record(&mut ctx, receiver, class);
    let base = named(&ctx, "", "A", Nullability::NotNull);
    let narrowed = named(&ctx, "", "B", Nullability::NotNull);
    let target = NarrowTarget::qualified(local(&ctx, "x"), ["p".into()]);
    ctx.refinements
        .narrow_target(&target, Narrowing::IsType(narrowed));
    assert_eq!(
        field_smartcast::<InferenceWalk>(&mut ctx, read, receiver, "p", owner, member, base),
        base
    );
    let pending = ctx
        .in_progress
        .unstable_type_tests
        .get(&read)
        .expect("type test demand");
    assert_eq!(pending.narrowed, narrowed);
    assert_eq!(pending.demands.len(), 1);
    assert!(ctx.in_progress.diagnostics.is_empty());
    ctx.refinements.clear_target(&target);
    assert_eq!(
        field_smartcast::<InferenceWalk>(&mut ctx, read, receiver, "p", owner, member, base),
        base
    );
    assert!(!ctx.in_progress.unstable_type_tests.contains_key(&read));
}

#[test]
fn assignment_targets_do_not_consult_member_stability() {
    let (mut fixture, sf) =
        TestDb::single_kotlin("class C(var p: String?)\nfun f(x: C) { x.p = null }");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 1);
    let assignment = expr(&ctx, |e| matches!(e, Expr::Assign { .. }));
    let Expr::Assign { target, .. } = ctx.bwsm.body.exprs[assignment] else {
        panic!("assignment");
    };
    let Expr::FieldAccess { receiver, .. } = ctx.bwsm.body.exprs[target] else {
        panic!("field");
    };
    let class = named(&ctx, "", "C", Nullability::NotNull);
    let TypeKind::Applied { base: owner, .. } = class.kind(db) else {
        panic!("class");
    };
    let owner = *owner;
    let member = ctx
        .type_decl(owner)
        .members(db)
        .iter()
        .find(|member| member.name.as_str() == "p")
        .expect("property")
        .member_index;
    crate::fixture::record(&mut ctx, receiver, class);
    let base = named(&ctx, "kotlin", "String", Nullability::Nullable);
    let place = NarrowTarget::qualified(local(&ctx, "x"), ["p".into()]);
    ctx.refinements.narrow_target(&place, Narrowing::NotNull);
    assert_eq!(
        field_smartcast::<InferenceWalk>(&mut ctx, target, receiver, "p", owner, member, base),
        base
    );
    assert!(!ctx.in_progress.unstable_smartcasts.contains_key(&target));
}

#[test]
fn member_callee_type_reads_only_the_call_receivers_qualified_fact() {
    let (mut fixture, sf) = TestDb::single_kotlin(
        "class C(val f: (() -> Unit)?)\nfun use(a: C, b: C) { a.f(); b.f() }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 1);
    let class = named(&ctx, "", "C", Nullability::NotNull);
    let TypeKind::Applied { base: owner, .. } = class.kind(db) else {
        panic!("class");
    };
    let owner = *owner;
    let member_index = ctx
        .type_decl(owner)
        .members(db)
        .iter()
        .find(|member| member.name.as_str() == "f")
        .expect("member")
        .member_index;
    let declared = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([]),
            ret: Type::new_unit(db),
            suspend: false,
        },
        Nullability::Nullable,
    );
    let nonnull = declared.with_top_nullability(db, Nullability::NotNull);
    let calls = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| match e {
            Expr::Call {
                receiver: Some(receiver),
                method_name,
                ..
            } if method_name == "f" => Some((id, *receiver)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(calls.len(), 2);
    for &(_, receiver) in &calls {
        crate::fixture::record(&mut ctx, receiver, class);
    }
    let (a_call, b_call) = if ctx.resolve_local(calls[0].1) == Some(binding(&ctx, "a")) {
        (calls[0].0, calls[1].0)
    } else {
        (calls[1].0, calls[0].0)
    };
    ctx.refinements.narrow_target(
        &NarrowTarget::qualified(local(&ctx, "a"), ["f".into()]),
        Narrowing::NotNull,
    );
    assert_eq!(
        member_callee_type::<InferenceWalk>(&ctx, a_call, CalledOn::Written, declared),
        nonnull
    );
    assert_eq!(
        member_callee_type::<InferenceWalk>(&ctx, b_call, CalledOn::Written, declared),
        declared
    );
    let cast = member_callee_cast::<InferenceWalk>(
        &mut ctx,
        a_call,
        CalledOn::Written,
        (owner, member_index),
        declared,
    );
    assert_eq!(cast.declared, declared);
    assert_eq!(cast.ty, nonnull);
    assert!(cast.unstable_report.is_none());
    let cast = member_callee_cast::<InferenceWalk>(
        &mut ctx,
        b_call,
        CalledOn::Written,
        (owner, member_index),
        declared,
    );
    assert_eq!(cast.ty, declared);
    assert!(cast.unstable_report.is_none());
}

#[test]
fn called_value_type_narrows_local_function_and_unmapped_unknown_values_stay_available() {
    let (mut fixture, sf) = TestDb::single_kotlin("fun use(f: (() -> Unit)?) { f() }");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let call = expr(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "f"),
    );
    let f = binding(&ctx, "f");
    let name = ResolvedName::Local(f);
    assert_eq!(called_value_type::<InferenceWalk>(&ctx, call, &name), None);
    assert!(unmapped_value_can_invoke::<InferenceWalk>(
        &ctx, call, &name
    ));
    let ty = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([]),
            ret: Type::new_unit(db),
            suspend: false,
        },
        Nullability::Nullable,
    );
    let nonnull = ty.with_top_nullability(db, Nullability::NotNull);
    ctx.binding_types.insert(f, InferTy::Resolved(ty));
    assert_eq!(
        called_value_type::<InferenceWalk>(&ctx, call, &name),
        Some(InferTy::Resolved(ty))
    );
    ctx.refinements
        .narrow_target(&local(&ctx, "f"), Narrowing::NotNull);
    assert_eq!(
        called_value_type::<InferenceWalk>(&ctx, call, &name),
        Some(InferTy::Resolved(nonnull))
    );
    assert!(!unmapped_value_can_invoke::<InferenceWalk>(
        &ctx, call, &name
    ));
    let primitive = Type::new_primitive(db, PrimitiveType::Int);
    ctx.binding_types.insert(f, InferTy::Resolved(primitive));
    assert!(!unmapped_value_can_invoke::<InferenceWalk>(
        &ctx, call, &name
    ));
    ctx.binding_types.insert(f, InferTy::IntLiteral);
    assert_eq!(
        called_value_type::<InferenceWalk>(&ctx, call, &name),
        Some(InferTy::IntLiteral)
    );
    assert!(!unmapped_value_can_invoke::<InferenceWalk>(
        &ctx, call, &name
    ));
}

#[test]
fn unresolved_intermediate_field_preserves_declared_type_and_clears_smart_cast_marker() {
    let source =
        "class Inner(val p: String?)\nclass Outer(val inner: Inner)\nfun f(x: Outer) = x.inner.p";
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 2);
    let read = ctx.bwsm.body.body_expr.expect("leaf read");
    let Expr::FieldAccess { receiver, .. } = ctx.bwsm.body.exprs[read] else {
        panic!("leaf read");
    };
    let Expr::FieldAccess { receiver: root, .. } = ctx.bwsm.body.exprs[receiver] else {
        panic!("intermediate read");
    };
    let outer_type = named(&ctx, "", "Outer", Nullability::NotNull);
    let inner_type = named(&ctx, "", "Inner", Nullability::NotNull);
    let TypeKind::Applied { base: outer, .. } = outer_type.kind(db) else {
        panic!("outer type");
    };
    let TypeKind::Applied { base: inner, .. } = inner_type.kind(db) else {
        panic!("inner type");
    };
    let outer_member = ctx
        .type_decl(*outer)
        .members(db)
        .iter()
        .find(|member| member.name.as_str() == "inner")
        .expect("intermediate member")
        .member_index;
    let inner_member = ctx
        .type_decl(*inner)
        .members(db)
        .iter()
        .find(|member| member.name.as_str() == "p")
        .expect("leaf member")
        .member_index;
    crate::fixture::record(&mut ctx, root, outer_type);
    crate::fixture::record(&mut ctx, receiver, inner_type);
    ctx.in_progress
        .field_resolutions
        .insert(receiver, Some((*outer, outer_member)));
    let target = NarrowTarget::qualified(local(&ctx, "x"), ["inner".into(), "p".into()]);
    ctx.refinements.narrow_target(&target, Narrowing::NotNull);
    let base = named(&ctx, "kotlin", "String", Nullability::Nullable);
    let narrowed = base.with_top_nullability(db, Nullability::NotNull);
    assert_eq!(
        field_smartcast::<InferenceWalk>(&mut ctx, read, receiver, "p", *inner, inner_member, base),
        narrowed
    );
    assert!(ctx.smart_casts.contains(&read));
    ctx.in_progress.field_resolutions.remove(receiver);
    assert!(ctx.refinements.has_narrowing(&target));
    assert_eq!(
        field_smartcast::<InferenceWalk>(&mut ctx, read, receiver, "p", *inner, inner_member, base),
        base
    );
    assert!(!ctx.smart_casts.contains(&read));
    assert!(!ctx.in_progress.unstable_smartcasts.contains_key(&read));
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn member_callee_cast_distinguishes_stable_mutable_and_custom_getter_properties() {
    for (declaration, unstable) in [
        ("val f: (() -> Unit)? = null", None),
        (
            "var f: (() -> Unit)? = null",
            Some(DiagnosticKind::KMutablePropertySmartcastImpossible),
        ),
        (
            "val f: (() -> Unit)? get() = null",
            Some(DiagnosticKind::KCustomGetterSmartcastImpossible),
        ),
    ] {
        let source = format!("class C {{ {declaration} }}\nfun use(x: C) = x.f()");
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let db = fixture.db();
        let mut ctx = context(db, sf, 1);
        let class = named(&ctx, "", "C", Nullability::NotNull);
        let TypeKind::Applied { base: owner, .. } = class.kind(db) else {
            panic!("class");
        };
        let member = ctx
            .type_decl(*owner)
            .members(db)
            .iter()
            .find(|member| member.name.as_str() == "f")
            .expect("property")
            .member_index;
        let call = ctx.bwsm.body.body_expr.expect("call");
        let Expr::Call {
            receiver: Some(receiver),
            ..
        } = ctx.bwsm.body.exprs[call]
        else {
            panic!("written receiver call");
        };
        crate::fixture::record(&mut ctx, receiver, class);
        let declared = vlie_test_mocks::inference::function_type(
            db,
            None,
            &[],
            Type::new_unit(db),
            false,
            Nullability::Nullable,
        );
        let narrowed = declared.with_top_nullability(db, Nullability::NotNull);
        let target = NarrowTarget::qualified(local(&ctx, "x"), ["f".into()]);
        ctx.refinements.narrow_target(&target, Narrowing::NotNull);
        let cast = member_callee_cast::<InferenceWalk>(
            &mut ctx,
            call,
            CalledOn::Written,
            (*owner, member),
            declared,
        );
        assert_eq!(cast.declared, declared);
        assert_eq!(cast.ty, narrowed);
        assert_eq!(
            cast.unstable_report.as_ref().map(|diag| diag.kind),
            unstable,
            "{source}"
        );
        assert_eq!(
            ctx.smart_casts.contains(&call),
            unstable.is_none(),
            "{source}"
        );
        if let Some(report) = cast.unstable_report {
            assert_eq!(report.range, ctx.expr_diagnostic_range(call));
            assert_eq!(report.args.last().map(|name| name.as_str()), Some("f"));
        }
        assert!(ctx.in_progress.diagnostics.is_empty());
    }
}

#[test]
fn unqualified_member_smartcast_uses_dispatch_receiver_and_property_stability() {
    for (declaration, unstable) in [
        ("val p: String? = null", None),
        (
            "var p: String? = null",
            Some(DiagnosticKind::KMutablePropertySmartcastImpossible),
        ),
        (
            "val p: String? get() = null",
            Some(DiagnosticKind::KCustomGetterSmartcastImpossible),
        ),
    ] {
        let source = format!("class C {{ {declaration}; fun use() = p }}");
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let db = fixture.db();
        let tree = vlie_item_tree::queries::item_tree(db, sf);
        let func = vlie_hir_queries::file_functions(db, sf)
            .into_iter()
            .find(|func| {
                func.function_item(db, tree)
                    .is_some_and(|item| item.name.as_str() == "use")
            })
            .expect("member function");
        let mut ctx = vlie_test_mocks::inference::context_for_function(db, sf, func);
        let read = ctx.bwsm.body.body_expr.expect("read");
        let class = named(&ctx, "", "C", Nullability::NotNull);
        let TypeKind::Applied { base: owner, .. } = class.kind(db) else {
            panic!("class");
        };
        let member = ctx
            .type_decl(*owner)
            .members(db)
            .iter()
            .find(|member| member.name.as_str() == "p")
            .expect("property")
            .member_index;
        ctx.in_progress.path_resolutions.insert(
            read,
            ResolvedName::Member {
                owner: *owner,
                member_index: member,
            },
        );
        let target = NarrowTarget::Property {
            receiver: PropertyReceiver::Dispatch(*owner),
            name: "p".into(),
        };
        let NarrowTarget::Property { name, .. } = &target else {
            panic!("property target");
        };
        let base = named(&ctx, "kotlin", "String", Nullability::Nullable);
        let narrowed = base.with_top_nullability(db, Nullability::NotNull);
        assert_eq!(
            member_smartcast::<InferenceWalk>(
                &mut ctx,
                read,
                name,
                (*owner, class),
                member,
                InferTy::Resolved(base)
            ),
            InferTy::Resolved(base)
        );
        assert!(!ctx.property_receivers.contains_key(&read));
        ctx.refinements.narrow_target(
            &NarrowTarget::Receiver(PropertyReceiver::Dispatch(*owner)),
            Narrowing::NotNull,
        );
        ctx.refinements.narrow_target(&target, Narrowing::NotNull);
        assert_eq!(
            member_smartcast::<InferenceWalk>(
                &mut ctx,
                read,
                name,
                (*owner, class),
                member,
                InferTy::Resolved(base)
            ),
            InferTy::Resolved(narrowed)
        );
        assert_eq!(
            ctx.property_receivers.get(&read),
            Some(&PropertyReceiver::Dispatch(*owner))
        );
        assert_eq!(ctx.smart_casts.contains(&read), unstable.is_none());
        assert_eq!(
            ctx.in_progress
                .unstable_smartcasts
                .get(&read)
                .map(|pending| pending.report.kind),
            unstable
        );
        assert!(ctx.in_progress.diagnostics.is_empty());
    }
}

#[test]
fn java_field_and_member_attribution_bypass_kotlin_property_narrowings() {
    let source = "class C { Object f(C x) { x.p(); return x.p; } Object p; }";
    let (mut fixture, sf) = TestDb::single_java(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let read = expr(
        &ctx,
        |e| matches!(e, Expr::FieldAccess { name, .. } if name == "p"),
    );
    let Expr::FieldAccess { receiver, .. } = ctx.bwsm.body.exprs[read] else {
        panic!("field");
    };
    let call = expr(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "p"),
    );
    let class = named(&ctx, "", "C", Nullability::NotNull);
    let TypeKind::Applied { base: owner, .. } = class.kind(db) else {
        panic!("class");
    };
    let member = ctx
        .type_decl(*owner)
        .members(db)
        .iter()
        .find(|m| m.name.as_str() == "p")
        .expect("member")
        .member_index;
    let declared = vlie_test_mocks::inference::function_type(
        db,
        None,
        &[],
        Type::new_unit(db),
        false,
        Nullability::Nullable,
    );
    let name = "p".into();
    for key in [
        NarrowTarget::qualified(local(&ctx, "x"), ["p".into()]),
        NarrowTarget::Property {
            receiver: PropertyReceiver::Dispatch(*owner),
            name: "p".into(),
        },
    ] {
        ctx.refinements.narrow_target(&key, Narrowing::NotNull);
    }
    assert_eq!(
        field_smartcast::<InferenceWalk>(&mut ctx, read, receiver, "p", *owner, member, declared),
        declared
    );
    assert_eq!(
        member_smartcast::<InferenceWalk>(
            &mut ctx,
            read,
            &name,
            (*owner, class),
            member,
            InferTy::Resolved(declared)
        ),
        InferTy::Resolved(declared)
    );
    let cast = member_callee_cast::<InferenceWalk>(
        &mut ctx,
        call,
        CalledOn::Written,
        (*owner, member),
        declared,
    );
    assert_eq!(cast.ty, declared);
    assert!(cast.unstable_report.is_none());
    assert!(ctx.smart_casts.is_empty());
    assert!(ctx.in_progress.unstable_smartcasts.is_empty());
}

#[test]
fn unprintable_narrowed_property_types_do_not_create_stability_diagnostics() {
    let source = "class C(var p: Any?)\nfun f(x: C) { x.p; x.p() }";
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 1);
    let read = expr(
        &ctx,
        |e| matches!(e, Expr::FieldAccess { name, .. } if name == "p"),
    );
    let Expr::FieldAccess { receiver, .. } = ctx.bwsm.body.exprs[read] else {
        panic!("field");
    };
    let call = expr(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "p"),
    );
    let Expr::Call {
        receiver: Some(call_receiver),
        ..
    } = ctx.bwsm.body.exprs[call]
    else {
        panic!("call");
    };
    let class = named(&ctx, "", "C", Nullability::NotNull);
    let TypeKind::Applied { base: owner, .. } = class.kind(db) else {
        panic!("class");
    };
    let member = ctx
        .type_decl(*owner)
        .members(db)
        .iter()
        .find(|m| m.name.as_str() == "p")
        .expect("member")
        .member_index;
    for id in [receiver, call_receiver] {
        crate::fixture::record(&mut ctx, id, class);
    }
    let nullable = named(&ctx, "kotlin", "Any", Nullability::Nullable);
    let nonnull = nullable.with_top_nullability(db, Nullability::NotNull);
    let error = Type::new_error(db);
    let key = NarrowTarget::qualified(local(&ctx, "x"), ["p".into()]);
    ctx.refinements
        .narrow_target(&key, Narrowing::IsType(error));
    assert_eq!(
        field_smartcast::<InferenceWalk>(&mut ctx, read, receiver, "p", *owner, member, nonnull),
        nonnull
    );
    let result =
        field_smartcast::<InferenceWalk>(&mut ctx, read, receiver, "p", *owner, member, nullable);
    assert!(result.has_error(db));
    let cast = member_callee_cast::<InferenceWalk>(
        &mut ctx,
        call,
        CalledOn::Written,
        (*owner, member),
        nullable,
    );
    assert!(cast.ty.has_error(db));
    assert!(cast.unstable_report.is_none());
    assert!(ctx.in_progress.unstable_type_tests.is_empty());
    assert!(ctx.in_progress.unstable_smartcasts.is_empty());
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn captured_delegated_property_uses_declaring_binding_for_read_and_invoke_stability() {
    let source = r#"
        fun f(delegate: Any) {
            val g by delegate
            class Nested { fun use() { g; g() } }
        }
    "#;
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let outer = context(db, sf, 0);
    let g = binding(&outer, "g");
    let nested = vlie_hir_queries::file_functions(db, sf)
        .into_iter()
        .find(|func| {
            vlie_hir_queries::function_body(db, *func)
                .body
                .exprs
                .iter()
                .any(|(_, e)| matches!(e, Expr::Call { method_name, .. } if method_name == "g"))
        })
        .expect("nested body");
    let mut ctx = vlie_test_mocks::inference::context_for_function(db, sf, nested);
    let call = expr(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "g"),
    );
    let read = expr(
        &ctx,
        |e| matches!(e, Expr::Path(path) if path.segments.first().is_some_and(|p| p == "g")),
    );
    let declared = vlie_test_mocks::inference::function_type(
        db,
        None,
        &[],
        Type::new_unit(db),
        false,
        Nullability::Nullable,
    );
    let narrowed = declared.with_top_nullability(db, Nullability::NotNull);
    let owner = outer.func;
    ctx.live_pcla_ancestors.insert(
        owner,
        Arc::new(LivePclaFrame {
            bindings: [(g, declared)].into_iter().collect(),
            receivers: Default::default(),
            class: nested.inner_class(db).expect("local class"),
            facts: Default::default(),
            aliases: Default::default(),
            implicit_params: None,
        }),
    );
    ctx.in_progress
        .path_resolutions
        .insert(read, ResolvedName::Captured { owner, binding: g });
    let key = NarrowTarget::Captured { owner, binding: g };
    ctx.refinements.narrow_target(&key, Narrowing::NotNull);
    assert_eq!(
        apply_local_smartcast::<InferenceWalk>(&mut ctx, read, owner, g, declared, narrowed),
        narrowed
    );
    let pending = ctx
        .in_progress
        .unstable_smartcasts
        .get(&read)
        .expect("captured property report");
    assert_eq!(
        pending.report.kind,
        DiagnosticKind::KDelegatedPropertySmartcastImpossible
    );
    assert_eq!(
        pending.report.args.last().map(|name| name.as_str()),
        Some("g")
    );
    check_unsafe_implicit_invoke(&mut ctx, call, owner, g);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KDelegatedPropertySmartcastImpossible
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0]
            .args
            .last()
            .map(|name| name.as_str()),
        Some("g")
    );
}
