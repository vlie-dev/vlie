// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_binary_declarations::InvocationKind;
use vlie_core::{KotlinVersion, TargetVersions};
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{Expr, ReturnScope, WhenCase};
use vlie_inference_context::context::{CallContractNarrowings, Expected};
use vlie_inference_flow_attribution::smart_cast_invalidation::{
    alias_assigned, begin_lambda_body, check_unsafe_implicit_invoke, clear_assigned_narrowings,
    clear_loop_narrowings, clear_narrowings_for_target, extension_accepts_nullable_receiver,
    invalidate_callback_writes, record_local_implications, record_ruled_out,
};
use vlie_inference_flow_facts::{NarrowTarget, Narrowing, VariableImplications};
use vlie_inference_overload_applicability::receiver_reachability::Reached;
use vlie_name_resolution::ResolvedName;
use vlie_test_mocks::{InferenceWalk, TestDb};
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use crate::fixture::{binding, context, expr, local};

mod captured_flow;

#[test]
fn assignment_kills_written_local_and_its_qualified_paths_only() {
    let (mut fixture, sf) =
        TestDb::single_kotlin("fun f(x: String?, y: String?) { var changed = x; changed = null }");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let assignment = expr(&ctx, |e| matches!(e, Expr::Assign { .. }));
    let Expr::Assign { target, .. } = ctx.bwsm.body.exprs[assignment] else {
        panic!("assignment");
    };
    let changed = local(&ctx, "changed");
    let sibling = local(&ctx, "y");
    let child = NarrowTarget::qualified(changed.clone(), ["member".into()]);
    for key in [&changed, &sibling, &child] {
        ctx.refinements.narrow_target(key, Narrowing::NotNull);
    }
    clear_assigned_narrowings(&mut ctx, assignment);
    assert!(!ctx.refinements.has_narrowing(&changed));
    assert!(!ctx.refinements.has_narrowing(&child));
    assert!(ctx.refinements.has_narrowing(&sibling));
    ctx.refinements.narrow_target(&changed, Narrowing::NotNull);
    clear_narrowings_for_target::<InferenceWalk>(&mut ctx, target);
    assert!(!ctx.refinements.has_narrowing(&changed));
    assert!(ctx.refinements.has_narrowing(&sibling));
    ctx.refinements.narrow_target(&changed, Narrowing::NotNull);
    clear_loop_narrowings(&mut ctx, assignment);
    assert!(!ctx.refinements.has_narrowing(&changed));
    assert!(ctx.refinements.has_narrowing(&sibling));
}

#[test]
fn java_loop_entry_clears_assignment_and_increment_targets() {
    let (mut fixture, sf) = TestDb::single_java(
        "class C { void f(Integer x, Object y, Object z) { while(true) { x++; y = null; } } }",
    );
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 0);
    let loop_id = expr(&ctx, |e| matches!(e, Expr::Loop { .. }));
    let x = local(&ctx, "x");
    let y = local(&ctx, "y");
    let z = local(&ctx, "z");
    for target in [&x, &y, &z] {
        ctx.refinements.narrow_target(target, Narrowing::NotNull);
    }
    clear_loop_narrowings(&mut ctx, loop_id);
    assert!(!ctx.refinements.has_narrowing(&x));
    assert!(!ctx.refinements.has_narrowing(&y));
    assert!(ctx.refinements.has_narrowing(&z));
}

#[test]
fn aliasing_a_stable_read_shares_its_current_narrowing() {
    let (mut fixture, sf) = TestDb::single_kotlin("fun f(x: String?, y: String?) = x");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let read = ctx.bwsm.body.body_expr.unwrap();
    let source = local(&ctx, "x");
    let target = local(&ctx, "y");
    ctx.refinements.narrow_target(&source, Narrowing::NotNull);
    alias_assigned::<InferenceWalk>(&mut ctx, &target, read);
    assert_eq!(ctx.refinements.representative(&target), source);
    assert!(ctx.refinements.has_narrowing(&target));
    alias_assigned::<InferenceWalk>(&mut ctx, &source, read);
    assert_eq!(ctx.refinements.representative(&source), source);
}

#[test]
fn mutable_local_has_no_boolean_implications_from_an_initializer() {
    let (mut fixture, sf) = TestDb::single_kotlin(
        "fun f(x: String?) { val stable = x != null; var mutable = x != null }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let init = expr(&ctx, |e| matches!(e, Expr::BinaryOp { .. }));
    let stable = binding(&ctx, "stable");
    let mutable = binding(&ctx, "mutable");
    let x = local(&ctx, "x");
    InferenceWalk::with_narrowings_of(
        |ctx, _| {
            (
                vec![(local(ctx, "x"), Narrowing::NotNull)],
                vec![(local(ctx, "x"), Narrowing::Null)],
            )
        },
        || record_local_implications::<InferenceWalk>(&mut ctx, stable, init, false, false),
    );
    let facts = ctx
        .refinements
        .implications_for(&NarrowTarget::Local(stable))
        .expect("immutable local implication");
    assert_eq!(facts.on_true, [(x.clone(), Narrowing::NotNull)]);
    assert_eq!(facts.on_false, [(x, Narrowing::Null)]);
    record_local_implications::<InferenceWalk>(&mut ctx, mutable, init, false, true);
    assert!(
        ctx.refinements
            .implications_for(&NarrowTarget::Local(mutable))
            .is_none()
    );
}

#[test]
fn unresolved_callback_drops_written_narrowing() {
    let (mut fixture, sf) = TestDb::single_kotlin(
        "fun f(x: String?, y: String?) { var changed = x; mystery { changed = null } }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let call = expr(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "mystery"),
    );
    let assignment = expr(&ctx, |e| matches!(e, Expr::Assign { .. }));
    let changed = local(&ctx, "changed");
    let sibling = local(&ctx, "y");
    ctx.refinements.narrow_target(&changed, Narrowing::NotNull);
    ctx.refinements.narrow_target(&sibling, Narrowing::NotNull);
    invalidate_callback_writes(&mut ctx, call, assignment);
    assert!(!ctx.refinements.has_narrowing(&changed));
    assert!(ctx.refinements.has_narrowing(&sibling));
}

#[test]
fn nullable_implicit_invoke_reports_until_flow_proves_the_function_non_null() {
    let (mut fixture, sf) = TestDb::single_kotlin("fun f(g: (() -> Unit)?) { g() }");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let call = expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let owner = ctx.func;
    let g = binding(&ctx, "g");
    check_unsafe_implicit_invoke(&mut ctx, call, owner, g);
    assert!(ctx.in_progress.diagnostics.is_empty());
    let function = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([]),
            ret: Type::new_unit(db),
            suspend: false,
        },
        Nullability::Nullable,
    );
    ctx.binding_types.insert(g, InferTy::Resolved(function));
    check_unsafe_implicit_invoke(&mut ctx, call, owner, g);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KUnsafeImplicitInvokeCall
    );
    ctx.in_progress.diagnostics.clear();
    ctx.refinements
        .narrow_target(&NarrowTarget::Local(g), Narrowing::NotNull);
    check_unsafe_implicit_invoke(&mut ctx, call, owner, g);
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn repeatedly_invoked_lambda_clears_its_written_facts_before_body_entry() {
    for (invocation, keeps) in [
        (Some(InvocationKind::ExactlyOnce), true),
        (Some(InvocationKind::AtLeastOnce), false),
        (None, true),
    ] {
        let (mut fixture, sf) =
            TestDb::single_kotlin("fun f(p: String?) { var x = p; val work = { x = null } }");
        fixture.seal_workspace();
        let db = fixture.db();
        let mut ctx = context(db, sf, 0);
        let lambda = expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
        let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
            panic!("lambda");
        };
        let x = local(&ctx, "x");
        let p = local(&ctx, "p");
        ctx.refinements.narrow_target(&x, Narrowing::NotNull);
        ctx.refinements.narrow_target(&p, Narrowing::NotNull);
        begin_lambda_body(&mut ctx, lambda, body, invocation, Expected::Nothing);
        assert_eq!(ctx.refinements.has_narrowing(&x), keeps);
        assert!(ctx.refinements.has_narrowing(&p));
        let frame = ctx.lambda_return_frames.last().expect("return frame");
        assert_eq!(frame.lambda, lambda);
        assert_eq!(frame.invocation, invocation);
    }
}

#[test]
fn exclusions_of_stable_when_subjects_are_recorded_only_in_supported_versions() {
    for (version, enabled) in [(KotlinVersion::V2_2, false), (KotlinVersion::V2_3, true)] {
        let (mut fixture, sf) = TestDb::single_kotlin("fun f(x: Boolean) = when(x) { true -> 1 }");
        fixture.seal_workspace();
        let versions = vlie_salsa::LanguageVersions::new(
            fixture.db(),
            Default::default(),
            TargetVersions {
                kotlin: version,
                ..TargetVersions::default()
            },
        );
        fixture.db_mut().set_language_versions(versions);
        let db = fixture.db();
        let mut ctx = context(db, sf, 0);
        let when = expr(&ctx, |e| matches!(e, Expr::Match { .. }));
        let Expr::Match { scrutinee, .. } = ctx.bwsm.body.exprs[when] else {
            panic!("when");
        };
        let target = local(&ctx, "x");
        let excluded = Narrowing::NotEqualTo(WhenCase::Boolean(false));
        ctx.refinements.narrow_target(&target, excluded.clone());
        record_ruled_out::<InferenceWalk>(&mut ctx, when, scrutinee);
        assert_eq!(
            ctx.ruled_out.get(&when).map(Box::as_ref),
            enabled.then_some([excluded].as_slice()),
            "{version:?}"
        );
        assert!(!ctx.ruled_out_locals.contains_key(&when));
        ctx.refinements.clear_target(&target);
        record_ruled_out::<InferenceWalk>(&mut ctx, when, scrutinee);
        assert!(!ctx.ruled_out.contains_key(&when));
    }
}

#[test]
fn candidate_receiver_nullability_comes_from_the_declared_extension_receiver() {
    let (mut fixture, sf) = TestDb::single_kotlin(
        "class C\nfun C?.accept() {}\nfun C.reject() {}\nfun f(x: C?) { x.accept() }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let ctx = context(db, sf, 3);
    let call = expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let actual = crate::fixture::named(&ctx, "", "C", Nullability::Nullable);
    let nullable = Reached::declared(ResolvedName::TopLevelFn {
        file: ctx.file,
        item_index: 1,
    });
    let nonnull = Reached::declared(ResolvedName::TopLevelFn {
        file: ctx.file,
        item_index: 2,
    });
    assert!(extension_accepts_nullable_receiver(
        &ctx, call, &nullable, actual
    ));
    assert!(!extension_accepts_nullable_receiver(
        &ctx, call, &nonnull, actual
    ));
    assert!(!extension_accepts_nullable_receiver(
        &ctx,
        call,
        &Reached::declared(ResolvedName::Error),
        actual
    ));
}

#[test]
fn extension_function_value_requires_an_appropriate_receiver() {
    let (mut fixture, sf) =
        TestDb::single_kotlin("class C\nfun f(x: C?, g: C?.() -> Unit) = x.g()");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 1);
    let call = expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let actual = crate::fixture::named(&ctx, "", "C", Nullability::Nullable);
    let nonnull = actual.with_top_nullability(db, Nullability::NotNull);
    let binding = binding(&ctx, "g");
    let candidate = Reached::declared(ResolvedName::Local(binding));
    for (receiver, accepts) in [(Some(actual), true), (Some(nonnull), false), (None, false)] {
        let callee = vlie_test_mocks::inference::function_type(
            db,
            receiver,
            &[],
            Type::new_unit(db),
            false,
            Nullability::NotNull,
        );
        ctx.binding_types.insert(binding, InferTy::Resolved(callee));
        assert_eq!(
            extension_accepts_nullable_receiver(&ctx, call, &candidate, actual),
            accepts,
            "{receiver:?}"
        );
    }
}

#[test]
fn nullable_implicit_invoke_with_capturing_write_defers_the_stability_diagnostic() {
    let (mut fixture, sf) = TestDb::single_kotlin(
        "fun f(initial: (() -> Unit)?) { var g = initial; val change = { g = null }; if (g != null) g() }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let call = expr(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "g"),
    );
    let owner = ctx.func;
    let g = binding(&ctx, "g");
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
    ctx.binding_types.insert(g, InferTy::Resolved(declared));
    ctx.refinements
        .narrow_target(&NarrowTarget::Local(g), Narrowing::NotNull);
    assert!(ctx.has_capture_candidates(owner, g));
    check_unsafe_implicit_invoke(&mut ctx, call, owner, g);
    assert!(ctx.in_progress.diagnostics.is_empty());
    let pending = ctx
        .in_progress
        .pending_local_smartcasts
        .get(&call)
        .expect("deferred stability diagnostic");
    assert_eq!(
        pending.kind,
        DiagnosticKind::KSmartcastImpossibleOnImplicitInvokeReceiver
    );
    assert_eq!(pending.owner, owner);
    assert_eq!(pending.binding, g);
    assert_eq!(pending.declared, declared);
    assert_eq!(
        pending.narrowed,
        declared.with_top_nullability(db, Nullability::NotNull)
    );
}

#[test]
fn selected_callback_preserves_captured_local_fact_for_stability_but_invalidates_children() {
    let (mut fixture, sf) = TestDb::single_kotlin(
        "fun consume(block: () -> Unit) {}\nfun f(x: String?, y: String?) { var changed = x; consume { changed = null } }",
    );
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 1);
    let call = expr(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "consume"),
    );
    let assignment = expr(&ctx, |e| matches!(e, Expr::Assign { .. }));
    let changed = local(&ctx, "changed");
    let child = NarrowTarget::qualified(changed.clone(), ["length".into()]);
    let sibling = local(&ctx, "y");
    for key in [&changed, &child, &sibling] {
        ctx.refinements.narrow_target(key, Narrowing::NotNull);
    }
    assert!(ctx.has_capture_candidates(ctx.func, binding(&ctx, "changed")));
    ctx.in_progress.path_resolutions.insert(
        call,
        ResolvedName::TopLevelFn {
            file: ctx.file,
            item_index: 0,
        },
    );
    invalidate_callback_writes(&mut ctx, call, assignment);
    assert!(ctx.refinements.has_narrowing(&changed));
    assert!(!ctx.refinements.has_narrowing(&child));
    assert!(ctx.refinements.has_narrowing(&sibling));
}

#[test]
fn delegated_local_cannot_alias_an_initializer_or_keep_a_callee_smart_cast() {
    let source = "fun f(delegate: Any) { val g by delegate; g() }";
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let call = expr(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "g"),
    );
    let owner = ctx.func;
    let g = binding(&ctx, "g");
    let g_target = local(&ctx, "g");
    let delegate_target = local(&ctx, "delegate");
    let delegate = binding(&ctx, "delegate");
    let read = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, _)| (ctx.resolve_local(id) == Some(delegate)).then_some(id))
        .expect("initializer delegate");
    ctx.refinements
        .narrow_target(&delegate_target, Narrowing::NotNull);
    alias_assigned::<InferenceWalk>(&mut ctx, &g_target, read);
    assert_eq!(ctx.refinements.representative(&g_target), g_target);
    assert!(!ctx.refinements.has_narrowing(&g_target));
    let declared = vlie_test_mocks::inference::function_type(
        db,
        None,
        &[],
        Type::new_unit(db),
        false,
        Nullability::Nullable,
    );
    ctx.binding_types.insert(g, InferTy::Resolved(declared));
    ctx.refinements.narrow_target(&g_target, Narrowing::NotNull);
    ctx.smart_casts.insert(call);
    check_unsafe_implicit_invoke(&mut ctx, call, owner, g);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    let diag = &ctx.in_progress.diagnostics[0];
    assert_eq!(
        diag.kind,
        DiagnosticKind::KDelegatedPropertySmartcastImpossible
    );
    assert_eq!(diag.range, ctx.expr_diagnostic_range(call));
    assert!(!ctx.smart_casts.contains(&call));
    assert!(!ctx.in_progress.pending_local_smartcasts.contains_key(&call));
}

#[test]
fn immutable_copy_inherits_value_implications_without_self_reference() {
    let source =
        "fun f(source: String?, other: String?) { val value = source; var mutable = source }";
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let source_binding = binding(&ctx, "source");
    let source_target = local(&ctx, "source");
    let init = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, _)| (ctx.resolve_local(id) == Some(source_binding)).then_some(id))
        .expect("initializer");
    let value = binding(&ctx, "value");
    let mutable = binding(&ctx, "mutable");
    let value_target = local(&ctx, "value");
    let mutable_target = local(&ctx, "mutable");
    let other = local(&ctx, "other");
    ctx.refinements.record_implications(
        source_binding,
        VariableImplications {
            on_true: vec![
                (other.clone(), Narrowing::NotNull),
                (value_target.clone(), Narrowing::NotNull),
            ],
            on_false: vec![(other.clone(), Narrowing::Null)],
            on_not_null: vec![(other.clone(), Narrowing::NotNull)],
            ..VariableImplications::default()
        },
    );
    record_local_implications::<InferenceWalk>(&mut ctx, value, init, true, false);
    let facts = ctx
        .refinements
        .implications_for(&value_target)
        .expect("copied implications");
    assert_eq!(facts.on_true, [(other.clone(), Narrowing::NotNull)]);
    assert_eq!(facts.on_false, [(other.clone(), Narrowing::Null)]);
    assert_eq!(facts.on_not_null, [(other.clone(), Narrowing::NotNull)]);
    assert!(facts.on_null.is_empty());
    record_local_implications::<InferenceWalk>(&mut ctx, mutable, init, false, true);
    assert!(ctx.refinements.implications_for(&mutable_target).is_none());
    alias_assigned::<InferenceWalk>(&mut ctx, &mutable_target, init);
    assert_eq!(
        ctx.refinements.representative(&mutable_target),
        source_target
    );
    record_local_implications::<InferenceWalk>(&mut ctx, mutable, init, false, true);
    assert_eq!(
        ctx.refinements.implications_for(&mutable_target),
        ctx.refinements.implications_for(&source_target)
    );
}

#[test]
fn captured_when_subject_records_one_deferred_identity_check_and_clears_stale_facts() {
    let (mut fixture, sf) = TestDb::single_kotlin(
        "fun f(input: Boolean) { var x = input; val change = { x = false }; when(x) { true -> 1 }; when { true -> 1 } }",
    );
    fixture.seal_workspace();
    let versions = vlie_salsa::LanguageVersions::new(
        fixture.db(),
        Default::default(),
        TargetVersions {
            kotlin: KotlinVersion::V2_3,
            ..Default::default()
        },
    );
    fixture.db_mut().set_language_versions(versions);
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let x = binding(&ctx, "x");
    let target = NarrowTarget::Local(x);
    let excluded = Narrowing::NotEqualTo(WhenCase::Boolean(false));
    let matches = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| match e {
            Expr::Match { scrutinee, .. } => Some((id, *scrutinee)),
            _ => None,
        })
        .collect::<Vec<_>>();
    let (subjectful, read) = matches
        .iter()
        .copied()
        .find(|&(_, read)| ctx.resolve_local(read) == Some(x))
        .expect("subjectful when");
    let (subjectless, synthetic) = matches
        .iter()
        .copied()
        .find(|&(id, _)| id != subjectful)
        .expect("subjectless when");
    ctx.refinements.narrow_target(&target, excluded.clone());
    assert!(ctx.has_capture_candidates(ctx.func, x));
    record_ruled_out::<InferenceWalk>(&mut ctx, subjectful, read);
    assert_eq!(
        ctx.ruled_out.get(&subjectful).map(Box::as_ref),
        Some([excluded.clone()].as_slice())
    );
    let candidates = &ctx.ruled_out_locals[&subjectful];
    assert_eq!(candidates.len(), 1);
    let (owner, binding, read_info) = &candidates[0];
    assert_eq!((*owner, *binding), (ctx.func, x));
    assert_eq!(read_info.expr, read);
    assert!(read_info.narrowed.is_none());
    ctx.ruled_out.insert(subjectless, Box::new([excluded]));
    record_ruled_out::<InferenceWalk>(&mut ctx, subjectless, synthetic);
    assert!(!ctx.ruled_out.contains_key(&subjectless));
    ctx.refinements.clear_target(&target);
    record_ruled_out::<InferenceWalk>(&mut ctx, subjectful, read);
    assert!(!ctx.ruled_out.contains_key(&subjectful));
    assert!(!ctx.ruled_out_locals.contains_key(&subjectful));
}

#[test]
fn unknown_in_place_invocation_clears_writes_but_at_most_once_retains_entry_facts() {
    for (classified, invocation, keeps) in [
        (true, None, false),
        (false, None, true),
        (true, Some(InvocationKind::Optional), true),
        (false, Some(InvocationKind::AtLeastOnce), false),
    ] {
        let (mut fixture, sf) =
            TestDb::single_kotlin("fun f(p: String?) { var x = p; val work = { x = null } }");
        fixture.seal_workspace();
        let db = fixture.db();
        let mut ctx = context(db, sf, 0);
        let lambda = expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
        let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
            panic!("lambda");
        };
        if classified {
            ctx.in_place_closures.insert(lambda);
        }
        let x = local(&ctx, "x");
        let p = local(&ctx, "p");
        ctx.refinements.narrow_target(&x, Narrowing::NotNull);
        ctx.refinements.narrow_target(&p, Narrowing::NotNull);
        begin_lambda_body(&mut ctx, lambda, body, invocation, Expected::Nothing);
        assert_eq!(
            ctx.refinements.has_narrowing(&x),
            keeps,
            "{classified}: {invocation:?}"
        );
        assert!(ctx.refinements.has_narrowing(&p));
        let frame = ctx
            .lambda_return_frames
            .last()
            .expect("lambda return frame");
        assert!(matches!(
            frame.scope,
            vlie_hir_queries::ReturnScope::KotlinLambda { .. }
        ));
        assert_eq!(frame.invocation, invocation);
        assert!(frame.returns.is_empty());
        assert!(frame.return_exits.is_empty());
    }
}

#[test]
fn non_null_supertype_narrowed_to_function_defers_capture_stability() {
    let source = "fun f(initial: Any) { var g = initial; val change = { g = 1 }; g() }";
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let call = expr(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "g"),
    );
    let owner = ctx.func;
    let g = binding(&ctx, "g");
    let base = crate::fixture::named(&ctx, "kotlin", "Any", Nullability::NotNull);
    let function = vlie_test_mocks::inference::function_type(
        db,
        None,
        &[],
        Type::new_unit(db),
        false,
        Nullability::NotNull,
    );
    ctx.binding_types.insert(g, InferTy::Resolved(base));
    ctx.refinements
        .narrow_target(&NarrowTarget::Local(g), Narrowing::IsType(function));
    assert!(ctx.has_capture_candidates(owner, g));
    check_unsafe_implicit_invoke(&mut ctx, call, owner, g);
    let pending = ctx
        .in_progress
        .pending_local_smartcasts
        .get(&call)
        .expect("capture stability");
    assert_eq!(
        pending.kind,
        DiagnosticKind::KSmartcastImpossibleOnImplicitInvokeReceiver
    );
    assert_eq!(pending.declared, base);
    assert_eq!(pending.narrowed, function);
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn kotlin_loop_prepass_preserves_operator_and_property_writes() {
    let source = r#"
        class C(var p: Int)
        fun f(c: C, initial: Int) {
            var x = initial; var y = initial; var z = initial
            while (true) { x++; y += 1; c.p = 2; z = 3 }
        }
    "#;
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 1);
    let loop_id = expr(&ctx, |e| matches!(e, Expr::Loop { .. }));
    let x = local(&ctx, "x");
    let y = local(&ctx, "y");
    let z = local(&ctx, "z");
    let property = NarrowTarget::qualified(local(&ctx, "c"), ["p".into()]);
    for key in [&x, &y, &z, &property] {
        ctx.refinements.narrow_target(key, Narrowing::NotNull);
    }
    clear_loop_narrowings(&mut ctx, loop_id);
    assert!(ctx.refinements.has_narrowing(&x));
    assert!(ctx.refinements.has_narrowing(&y));
    assert!(ctx.refinements.has_narrowing(&property));
    assert!(!ctx.refinements.has_narrowing(&z));
}

#[test]
fn typed_safe_call_initializer_retains_receiver_and_null_contract_but_not_selector() {
    let source = "class C(val p: String?)\nfun f(x: C?, y: String?) { val value: String? = x?.p }";
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 1);
    let init = expr(&ctx, |e| matches!(e, Expr::SafeCall { .. }));
    let x = local(&ctx, "x");
    let y = local(&ctx, "y");
    let selector = NarrowTarget::qualified(x.clone(), ["p".into()]);
    ctx.refinements.defer_continuation();
    ctx.refinements.narrow_target(&x, Narrowing::NotNull);
    ctx.refinements.narrow_target(&selector, Narrowing::NotNull);
    ctx.refinements.join_safe_call(init);
    ctx.call_contract_narrowings.insert(
        init,
        CallContractNarrowings {
            on_null: vec![(y.clone(), Narrowing::Null)],
            ..Default::default()
        },
    );
    let value = binding(&ctx, "value");
    InferenceWalk::with_narrowings_of(
        |_, _| (Vec::new(), Vec::new()),
        || {
            record_local_implications::<InferenceWalk>(&mut ctx, value, init, true, false);
        },
    );
    let imp = ctx
        .refinements
        .implications_for(&NarrowTarget::Local(value))
        .expect("implications");
    assert_eq!(imp.on_not_null, [(x, Narrowing::NotNull)]);
    assert_eq!(imp.on_null, [(y, Narrowing::Null)]);
    assert!(imp.on_true.is_empty() && imp.on_false.is_empty());
}

#[test]
fn java_lambda_return_scope_and_implicit_invoke_use_java_rules() {
    let source = "class C { void f(Runnable g) { Runnable r = () -> {}; g(); } }";
    let (mut fixture, sf) = TestDb::single_java(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let lambda = expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
        panic!("lambda");
    };
    let call = expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let g = binding(&ctx, "g");
    let declared = vlie_test_mocks::inference::function_type(
        db,
        None,
        &[],
        Type::new_unit(db),
        false,
        Nullability::Nullable,
    );
    ctx.binding_types.insert(g, InferTy::Resolved(declared));
    let owner = ctx.func;
    check_unsafe_implicit_invoke(&mut ctx, call, owner, g);
    assert!(ctx.in_progress.diagnostics.is_empty());
    assert!(ctx.in_progress.pending_local_smartcasts.is_empty());
    begin_lambda_body(&mut ctx, lambda, body, None, Expected::Nothing);
    let frame = ctx.lambda_return_frames.last().expect("frame");
    assert_eq!(frame.scope, ReturnScope::JavaLambda);
    assert_eq!(frame.lambda, lambda);
    assert!(frame.return_exits.is_empty());
}

#[test]
fn kotlin_lambda_body_uses_implicit_call_label_when_no_written_label_exists() {
    let (mut fixture, sf) = TestDb::single_kotlin("fun f() { val r = { 1 } }");
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 0);
    let lambda = expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
        panic!("lambda");
    };
    ctx.implicit_lambda_labels.insert(lambda, "caller".into());
    begin_lambda_body(
        &mut ctx,
        lambda,
        body,
        Some(InvocationKind::Optional),
        Expected::Nothing,
    );
    let frame = ctx.lambda_return_frames.last().expect("return frame");
    assert_eq!(
        frame.scope,
        vlie_hir_queries::ReturnScope::KotlinLambda {
            label: None,
            call_label: Some("caller".into())
        }
    );
    assert_eq!(frame.invocation, Some(InvocationKind::Optional));
    assert!(frame.returns.is_empty());
}

#[test]
fn implicit_invoke_ignores_non_functions_and_unprintable_nullable_functions() {
    let (mut fixture, sf) = TestDb::single_kotlin("fun f(g: Any) = g()");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let call = ctx.bwsm.body.body_expr.expect("call");
    let g = binding(&ctx, "g");
    let owner = ctx.func;
    let any = crate::fixture::named(&ctx, "kotlin", "Any", Nullability::NotNull);
    let unprintable = vlie_test_mocks::inference::function_type(
        db,
        None,
        &[],
        Type::new_error(db),
        false,
        Nullability::Nullable,
    );
    for ty in [any, unprintable] {
        ctx.binding_types.insert(g, InferTy::Resolved(ty));
        check_unsafe_implicit_invoke(&mut ctx, call, owner, g);
        assert!(ctx.in_progress.diagnostics.is_empty(), "{ty:?}");
        assert!(
            ctx.in_progress.pending_local_smartcasts.is_empty(),
            "{ty:?}"
        );
    }
}

#[test]
fn alias_assignment_ignores_self_write_and_non_local_destinations() {
    let source = "class C(val p: String?)\nfun f(x: String?, c: C) = x";
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 1);
    let read = ctx.bwsm.body.body_expr.expect("read");
    let x = local(&ctx, "x");
    let p = NarrowTarget::qualified(local(&ctx, "c"), ["p".into()]);
    ctx.refinements.narrow_target(&x, Narrowing::NotNull);
    alias_assigned::<InferenceWalk>(&mut ctx, &x, read);
    assert_eq!(ctx.refinements.representative(&x), x);
    alias_assigned::<InferenceWalk>(&mut ctx, &p, read);
    assert_eq!(ctx.refinements.representative(&p), p);
    assert!(!ctx.refinements.has_narrowing(&p));
    assert!(ctx.refinements.has_narrowing(&x));
}

#[test]
fn residual_unprintable_delegated_callee_retires_cast_without_stability_report() {
    let (mut fixture, sf) = TestDb::single_kotlin("fun f(delegate: Any) { val g by delegate; g() }");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let call = expr(&ctx, |e| matches!(e, Expr::Call { method_name, .. } if method_name == "g"));
    let owner = ctx.func;
    let binding = binding(&ctx, "g");
    let target = NarrowTarget::Local(binding);
    let error = Type::new_error(db);
    let declared = vlie_test_mocks::inference::function_type(
        db, None, &[], error, false, Nullability::Nullable,
    );
    ctx.binding_types.insert(binding, InferTy::Resolved(declared));
    ctx.refinements.narrow_target(&target, Narrowing::NotNull);
    let narrowed = declared.with_top_nullability(db, Nullability::NotNull);
    assert_eq!(ctx.callee_type(call, &target, declared), narrowed);
    ctx.smart_casts.insert(call);
    check_unsafe_implicit_invoke(&mut ctx, call, owner, binding);
    assert!(!ctx.smart_casts.contains(&call));
    assert!(ctx.in_progress.diagnostics.is_empty());
    assert!(!ctx.in_progress.pending_local_smartcasts.contains_key(&call));
}

#[test]
fn residual_recovered_property_with_unresolved_receiver_identity_cannot_share_facts() {
    let source = r#"
        class C(val p: String?) {
            fun f(y: String?) = when(this@missing.p) { null -> 1; else -> 2 }
        }
    "#;
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let tree = vlie_item_tree::queries::item_tree(db, sf);
    let func = vlie_hir_queries::file_functions(db, sf)
        .into_iter()
        .find(|func| {
            func.function_item(db, tree)
                .is_some_and(|item| item.name.as_str() == "f")
        })
        .expect("member body");
    let mut ctx = vlie_test_mocks::inference::context_for_function(db, sf, func);
    let when = ctx.bwsm.body.body_expr.expect("when");
    let Expr::Match { scrutinee: subject, .. } = ctx.bwsm.body.exprs[when] else {
        panic!("when");
    };
    let Expr::FieldAccess { receiver, .. } = ctx.bwsm.body.exprs[subject] else {
        panic!("property access");
    };
    assert!(matches!(&ctx.bwsm.body.exprs[receiver], Expr::This { qualifier: Some(label) } if label == "missing"));
    let class = crate::fixture::named(&ctx, "", "C", Nullability::NotNull);
    let TypeKind::Applied { base: owner, .. } = class.kind(db) else {
        panic!("class");
    };
    let member = ctx.type_decl(*owner).members(db).iter()
        .find(|m| m.name.as_str() == "p").expect("member").member_index;
    // Recovery knows the declaration and type, but cannot resolve the label
    // to a receiver identity. Neither consumer may invent a flow place.
    crate::fixture::record(&mut ctx, receiver, class);
    ctx.in_progress.field_resolutions.insert(subject, Some((*owner, member)));
    let target = local(&ctx, "y");
    alias_assigned::<InferenceWalk>(&mut ctx, &target, subject);
    assert_eq!(ctx.refinements.representative(&target), target);
    assert!(!ctx.refinements.has_narrowing(&target));
    ctx.ruled_out.insert(when, Box::new([Narrowing::NotEqualTo(WhenCase::Boolean(true))]));
    record_ruled_out::<InferenceWalk>(&mut ctx, when, subject);
    assert!(!ctx.ruled_out.contains_key(&when));
    assert!(!ctx.ruled_out_locals.contains_key(&when));
}
