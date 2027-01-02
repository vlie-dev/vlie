// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{Expr, PropertyReceiver};
use vlie_inference_contract_attribution_kotlin::narrow_places::{CalledOn, resolve_narrow_target};
use vlie_inference_flow_attribution::smart_cast_application::{
    apply_local_smartcast, field_smartcast, member_callee_cast, member_callee_type, member_smartcast,
};
use vlie_inference_flow_facts::{NarrowTarget, Narrowing};
use vlie_name_resolution::ResolvedName;
use vlie_test_mocks::{InferenceWalk, TestDb};
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use crate::fixture::{binding, context, named};

#[test]
fn unwritten_member_callee_uses_dispatch_fact_and_property_stability() {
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
        let source = format!("class C {{ {declaration}; fun use() = f() }}");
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
            .expect("member body");
        let mut ctx = vlie_test_mocks::inference::context_for_function(db, sf, func);
        ctx.record_lowering_facts = true;
        let call = ctx.bwsm.body.body_expr.expect("call");
        assert!(matches!(
            ctx.bwsm.body.exprs[call],
            Expr::Call { receiver: None, .. }
        ));
        let class = named(&ctx, "", "C", Nullability::NotNull);
        let TypeKind::Applied { base: owner, .. } = class.kind(db) else {
            panic!("class");
        };
        let member = ctx
            .type_decl(*owner)
            .members(db)
            .iter()
            .find(|member| member.name.as_str() == "f")
            .expect("member")
            .member_index;
        let dispatch = PropertyReceiver::Dispatch(*owner);
        let on = CalledOn::Implicit(dispatch);
        let target = NarrowTarget::Property {
            receiver: dispatch,
            name: "f".into(),
        };
        let declared = vlie_test_mocks::inference::function_type(
            db,
            None,
            &[],
            Type::new_unit(db),
            false,
            Nullability::Nullable,
        );
        let narrowed = declared.with_top_nullability(db, Nullability::NotNull);
        assert_eq!(
            member_callee_type::<InferenceWalk>(&ctx, call, on, declared),
            declared
        );
        ctx.refinements.narrow_target(&target, Narrowing::NotNull);
        let cast =
            member_callee_cast::<InferenceWalk>(&mut ctx, call, on, (*owner, member), declared);
        assert_eq!(cast.declared, declared, "{declaration}");
        assert_eq!(cast.ty, narrowed, "{declaration}");
        assert_eq!(
            cast.unstable_report.as_ref().map(|report| report.kind),
            unstable,
            "{declaration}"
        );
        if let Some(report) = cast.unstable_report {
            assert_eq!(
                report.range,
                ctx.expr_diagnostic_range(call),
                "{declaration}"
            );
            assert_eq!(
                report.args.last().map(|name| name.as_str()),
                Some("f"),
                "{declaration}"
            );
        }
        assert_eq!(
            ctx.smart_casts.contains(&call),
            unstable.is_none(),
            "{declaration}"
        );
        assert_eq!(
            ctx.smart_cast_declared_types.get(&call),
            unstable.is_none().then_some(&(declared, narrowed)),
            "{declaration}"
        );
        assert!(ctx.in_progress.diagnostics.is_empty(), "{declaration}");
    }
}

#[test]
fn inherited_java_field_does_not_apply_non_null_property_type_test() {
    let source = "class C : Parent() { fun use() = p }";
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.add_java("public class Parent { public Object p; }");
    fixture.seal_workspace();
    let db = fixture.db();
    let tree = vlie_item_tree::queries::item_tree(db, sf);
    let func = vlie_hir_queries::file_functions(db, sf)
        .into_iter()
        .find(|func| {
            func.function_item(db, tree)
                .is_some_and(|item| item.name.as_str() == "use")
        })
        .expect("member body");
    let mut ctx = vlie_test_mocks::inference::context_for_function(db, sf, func);
    let read = ctx.bwsm.body.body_expr.expect("field read");
    let class = named(&ctx, "", "C", Nullability::NotNull);
    let parent = named(&ctx, "", "Parent", Nullability::NotNull);
    let TypeKind::Applied { base: owner, .. } = parent.kind(db) else {
        panic!("parent class");
    };
    let TypeKind::Applied { base: dispatch, .. } = class.kind(db) else {
        panic!("dispatch class");
    };
    let member = ctx
        .type_decl(*owner)
        .members(db)
        .iter()
        .find(|member| member.name.as_str() == "p")
        .expect("field")
        .member_index;
    ctx.in_progress.path_resolutions.insert(
        read,
        ResolvedName::Member {
            owner: *owner,
            member_index: member,
        },
    );
    let target = NarrowTarget::Property {
        receiver: PropertyReceiver::Dispatch(*dispatch),
        name: "p".into(),
    };
    let NarrowTarget::Property { name, .. } = &target else {
        panic!("property target");
    };
    let base = named(&ctx, "kotlin", "Any", Nullability::NotNull);
    let narrowed = named(&ctx, "kotlin", "String", Nullability::NotNull);
    assert_eq!(
        resolve_narrow_target::<InferenceWalk>(&ctx, read),
        Some(target.clone())
    );
    ctx.refinements
        .narrow_target(&target, Narrowing::IsType(narrowed));
    assert!(ctx.refinements.has_narrowing(&target));
    assert_ne!(
        ctx.refinements.narrowed_type_target(&target, base, db),
        base
    );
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
    assert!(ctx.smart_casts.is_empty());
    assert!(ctx.in_progress.unstable_type_tests.is_empty());
    assert!(ctx.in_progress.unstable_smartcasts.is_empty());
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn stable_non_null_property_type_test_and_literal_recovery_use_distinct_paths() {
    let source = r#"
        open class A
        class B : A()
        class C(val p: A) { fun use() = p }
    "#;
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let tree = vlie_item_tree::queries::item_tree(db, sf);
    let func = vlie_hir_queries::file_functions(db, sf)
        .into_iter()
        .find(|func| {
            func.function_item(db, tree)
                .is_some_and(|item| item.name.as_str() == "use")
        })
        .expect("member body");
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
        .expect("member")
        .member_index;
    ctx.in_progress.path_resolutions.insert(
        read,
        ResolvedName::Member {
            owner: *owner,
            member_index: member,
        },
    );
    let dispatch = PropertyReceiver::Dispatch(*owner);
    let target = NarrowTarget::Property {
        receiver: dispatch,
        name: "p".into(),
    };
    let NarrowTarget::Property { name, .. } = &target else {
        panic!("property target");
    };
    assert_eq!(
        resolve_narrow_target::<InferenceWalk>(&ctx, read),
        Some(target.clone())
    );
    let base = named(&ctx, "", "A", Nullability::NotNull);
    let narrowed = named(&ctx, "", "B", Nullability::NotNull);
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
        InferTy::Resolved(base)
    );
    assert!(!ctx.smart_casts.contains(&read));
    ctx.refinements
        .narrow_target(&target, Narrowing::IsType(narrowed));
    assert_eq!(
        member_smartcast::<InferenceWalk>(
            &mut ctx,
            read,
            name,
            (*owner, class),
            member,
            InferTy::IntLiteral
        ),
        InferTy::IntLiteral
    );
    assert!(!ctx.smart_casts.contains(&read));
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
    assert!(ctx.smart_casts.contains(&read));
    assert!(ctx.in_progress.unstable_type_tests.is_empty());
    assert!(ctx.in_progress.unstable_smartcasts.is_empty());
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn java_local_flow_narrowing_has_no_kotlin_smartcast_or_capture_demand() {
    let source = "class C { Object f(Object x) { return x; } }";
    let (mut fixture, sf) = TestDb::single_java(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let x = binding(&ctx, "x");
    let read = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, _)| (ctx.resolve_local(id) == Some(x)).then_some(id))
        .expect("read");
    let owner = ctx.func;
    let declared = named(&ctx, "java.lang", "Object", Nullability::Unknown);
    let narrowed = named(&ctx, "java.lang", "String", Nullability::NotNull);
    ctx.record_lowering_facts = true;
    assert_eq!(
        apply_local_smartcast::<InferenceWalk>(&mut ctx, read, owner, x, declared, narrowed),
        narrowed
    );
    assert!(!ctx.smart_casts.contains(&read));
    assert!(!ctx.smart_cast_declared_types.contains_key(&read));
    assert!(ctx.in_progress.pending_local_smartcasts.is_empty());
    assert!(ctx.in_progress.unstable_smartcasts.is_empty());
    assert!(ctx.in_progress.unstable_type_tests.is_empty());
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn residual_non_null_mutable_property_preserves_declared_type_and_records_consumer_demand() {
    let source = "open class Base\nclass Sub: Base()\nclass C(var p: Base)\nfun f(c: C) = c.p";
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 3);
    let read = ctx.bwsm.body.body_expr.expect("property read");
    let Expr::FieldAccess { receiver, .. } = ctx.bwsm.body.exprs[read] else {
        panic!("field");
    };
    let class = named(&ctx, "", "C", Nullability::NotNull);
    let TypeKind::Applied { base: owner, .. } = class.kind(db) else {
        panic!("class");
    };
    let member = ctx.type_decl(*owner).members(db).iter().find(|m| m.name.as_str() == "p").expect("member").member_index;
    crate::fixture::record(&mut ctx, receiver, class);
    let place = NarrowTarget::qualified(crate::fixture::local(&ctx, "c"), ["p".into()]);
    let base = named(&ctx, "", "Base", Nullability::NotNull);
    let sub = named(&ctx, "", "Sub", Nullability::NotNull);
    ctx.record_lowering_facts = true;
    ctx.refinements.narrow_target(&place, Narrowing::IsType(sub));
    assert_eq!(field_smartcast::<InferenceWalk>(&mut ctx, read, receiver, "p", *owner, member, base), base);
    let deferred = ctx.in_progress.unstable_type_tests.get(&read).expect("consumer demand");
    assert_eq!(deferred.narrowed, sub);
    let [vlie_inference_context::context::SmartcastDemand::Member(demand)] = deferred.demands.as_slice() else {
        panic!("one member demand");
    };
    assert_eq!(demand.declared, base);
    assert_eq!(demand.report.kind, DiagnosticKind::KMutablePropertySmartcastImpossible);
    assert_eq!(demand.report.range, ctx.expr_diagnostic_range(read));
    assert_eq!(demand.report.args.last().map(|name| name.as_str()), Some("p"));
    assert!(ctx.in_progress.diagnostics.is_empty());
    assert!(!ctx.smart_casts.contains(&read));
    assert!(!ctx.smart_cast_declared_types.contains_key(&read));
    ctx.refinements.clear_target(&place);
    assert_eq!(field_smartcast::<InferenceWalk>(&mut ctx, read, receiver, "p", *owner, member, base), base);
    assert!(!ctx.in_progress.unstable_type_tests.contains_key(&read));
}

#[test]
fn residual_inherited_java_field_callee_does_not_get_kotlin_member_cast() {
    let (mut fixture, sf) = TestDb::single_kotlin("class C : Parent() { fun use() = p() }");
    fixture.add_java("public class Parent { public Object p; }");
    fixture.seal_workspace();
    let db = fixture.db();
    let tree = vlie_item_tree::queries::item_tree(db, sf);
    let func = vlie_hir_queries::file_functions(db, sf).into_iter().find(|func| {
        func.function_item(db, tree).is_some_and(|item| item.name.as_str() == "use")
    }).expect("member body");
    let mut ctx = vlie_test_mocks::inference::context_for_function(db, sf, func);
    let call = ctx.bwsm.body.body_expr.expect("call");
    let parent = named(&ctx, "", "Parent", Nullability::NotNull);
    let class = named(&ctx, "", "C", Nullability::NotNull);
    let TypeKind::Applied { base: owner, .. } = parent.kind(db) else {
        panic!("parent");
    };
    let TypeKind::Applied { base: dispatch, .. } = class.kind(db) else {
        panic!("class");
    };
    let member = ctx.type_decl(*owner).members(db).iter().find(|m| m.name.as_str() == "p").expect("field").member_index;
    let receiver = PropertyReceiver::Dispatch(*dispatch);
    let on = CalledOn::Implicit(receiver);
    let place = NarrowTarget::Property { receiver, name: "p".into() };
    let base = named(&ctx, "kotlin", "Any", Nullability::NotNull);
    let function = vlie_test_mocks::inference::function_type(db, None, &[], Type::new_unit(db), false, Nullability::NotNull);
    ctx.refinements.narrow_target(&place, Narrowing::IsType(function));
    assert_eq!(member_callee_type::<InferenceWalk>(&ctx, call, on, base), function);
    let cast = member_callee_cast::<InferenceWalk>(&mut ctx, call, on, (*owner, member), base);
    assert_eq!(cast.declared, base);
    assert_eq!(cast.ty, base);
    assert!(cast.unstable_report.is_none());
    assert!(ctx.smart_casts.is_empty());
    assert!(ctx.in_progress.diagnostics.is_empty());
}
