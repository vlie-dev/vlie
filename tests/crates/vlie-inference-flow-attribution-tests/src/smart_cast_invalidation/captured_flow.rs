// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use vlie_core::{KotlinVersion, TargetVersions};
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{Expr, WhenCase};
use vlie_inference_context::context::{CallContractNarrowings, Invocation, LivePclaFrame};
use vlie_inference_context::refinements::compute_captured_mutated_locals;
use vlie_inference_flow_attribution::smart_cast_invalidation::{
    check_unsafe_implicit_invoke, invalidate_callback_writes, record_local_implications,
    record_ruled_out,
};
use vlie_inference_flow_facts::{NarrowTarget, Narrowing, VariableImplications};
use vlie_name_resolution::ResolvedName;
use vlie_test_mocks::inference::{context_for_function, function_type};
use vlie_test_mocks::{InferenceWalk, TestDb};
use vlie_type_model::{InferTy, Nullability, Type, TypeArg, TypeKind};

use crate::fixture::{binding, context, expr, local, named};

#[test]
fn callback_resolution_preserves_captured_identity_only_for_selected_calls() {
    let source = r#"
        class Box(var p: String?)
        fun consume(block: () -> Unit) {}
        fun outer(initial: String?) {
            var changed = initial
            class Nested {
                fun consume(block: () -> Unit) {}
                fun use(box: Box) {
                    consume { changed = null; box.p = null }
                }
            }
        }
    "#;
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let outer = context(db, sf, 2);
    let changed = binding(&outer, "changed");
    let owner = outer.func;
    let captures = Arc::new(compute_captured_mutated_locals(db, owner, &outer.bwsm));
    assert!(captures.reassigns(changed, |_| false));
    let nested = vlie_hir_queries::file_functions(db, sf)
        .into_iter()
        .find(|func| {
            vlie_hir_queries::function_body(db, *func).body.exprs.iter().any(|(_, e)|
            matches!(e, Expr::Call { method_name, .. } if method_name == "consume"))
        })
        .expect("nested body");
    let mut ctx = context_for_function(db, sf, nested);
    ctx.enclosing_captures.insert(owner, captures);
    let call = expr(&ctx, |e| {
        matches!(e, Expr::Call { method_name, .. }
        if method_name == "consume")
    });
    let lambda = expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
        panic!("callback body");
    };
    let written = expr(&ctx, |e| {
        matches!(e, Expr::Path(path)
        if path.segments.first().is_some_and(|p| p == "changed"))
    });
    ctx.in_progress.path_resolutions.insert(
        written,
        ResolvedName::Captured {
            owner,
            binding: changed,
        },
    );
    let target = NarrowTarget::Captured {
        owner,
        binding: changed,
    };
    assert!(ctx.has_capture_candidates(owner, changed));
    let dependent = NarrowTarget::qualified(target.clone(), ["length".into()]);
    let box_target = local(&ctx, "box");
    let property = NarrowTarget::qualified(box_target.clone(), ["p".into()]);
    let receiver_owner = vlie_hir_queries::inner_class_type_id(db, nested).expect("nested owner");
    let members = vlie_hir_queries::local_or_anon_members(db, receiver_owner).expect("members");
    let member_index = members
        .iter()
        .position(|member| {
            matches!(member, vlie_item_tree::MemberItem::Method(function)
            if function.name.as_str() == "consume")
        })
        .expect("callback member") as u32;
    let top_level = ResolvedName::TopLevelFn {
        file: ctx.file,
        item_index: 1,
    };
    let member = ResolvedName::Member {
        owner: receiver_owner,
        member_index,
    };
    for (name, invoked, preserved) in [
        (None, false, false),
        (Some(ResolvedName::Error), false, false),
        (Some(top_level), false, true),
        (Some(member), false, true),
        (Some(ResolvedName::Error), true, true),
        (None, true, true),
    ] {
        if let Some(name) = name.clone() {
            ctx.in_progress.path_resolutions.insert(call, name);
        } else {
            ctx.in_progress.path_resolutions.remove(call);
        }
        if invoked {
            ctx.in_progress.invocations.insert(
                call,
                Invocation {
                    polymorphic_signature: false,
                    member: (receiver_owner, member_index),
                    vararg_element: None,
                    method_type_params: None,
                    signature_parameters: None,
                    signature_result: None,
                    unchecked_args: Vec::new(),
                    unchecked_bound: false,
                },
            );
        } else {
            ctx.in_progress.invocations.remove(&call);
        }
        for place in [&target, &dependent, &box_target, &property] {
            ctx.refinements.narrow_target(place, Narrowing::NotNull);
        }
        invalidate_callback_writes(&mut ctx, call, body);
        assert_eq!(
            ctx.refinements.has_narrowing(&target),
            preserved,
            "{name:?}, {invoked}"
        );
        assert!(
            !ctx.refinements.has_narrowing(&dependent),
            "{name:?}, {invoked}"
        );
        assert!(
            !ctx.refinements.has_narrowing(&property),
            "{name:?}, {invoked}"
        );
        assert!(
            ctx.refinements.has_narrowing(&box_target),
            "{name:?}, {invoked}"
        );
        assert!(
            ctx.in_progress.diagnostics.is_empty(),
            "{name:?}, {invoked}"
        );
    }
}

#[test]
fn local_place_initializer_combines_contract_and_value_implications_for_immutable_copy() {
    let source = r#"
        fun f(source: Boolean?, x: String?, y: String?) {
            val copy: Boolean? = source
            var change: Boolean? = source
        }
    "#;
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 0);
    let src = binding(&ctx, "source");
    let copy = binding(&ctx, "copy");
    let change = binding(&ctx, "change");
    let init = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, _)| (ctx.resolve_local(id) == Some(src)).then_some(id))
        .expect("source read");
    let copy_target = NarrowTarget::Local(copy);
    let change_target = NarrowTarget::Local(change);
    let x = local(&ctx, "x");
    let y = local(&ctx, "y");
    ctx.refinements.record_implications(
        src,
        VariableImplications {
            on_true: vec![(x.clone(), Narrowing::NotNull)],
            on_false: vec![(x.clone(), Narrowing::Null)],
            on_not_null: vec![(x.clone(), Narrowing::NotNull)],
            on_null: vec![(x.clone(), Narrowing::Null)],
        },
    );
    ctx.call_contract_narrowings.insert(
        init,
        CallContractNarrowings {
            on_true: vec![
                (copy_target.clone(), Narrowing::NotNull),
                (y.clone(), Narrowing::NotNull),
            ],
            on_false: vec![
                (copy_target.clone(), Narrowing::Null),
                (y.clone(), Narrowing::Null),
            ],
            on_not_null: vec![
                (copy_target.clone(), Narrowing::NotNull),
                (y.clone(), Narrowing::NotNull),
            ],
            on_null: vec![
                (copy_target.clone(), Narrowing::Null),
                (y.clone(), Narrowing::Null),
            ],
        },
    );
    record_local_implications::<InferenceWalk>(&mut ctx, copy, init, true, false);
    let actual = ctx
        .refinements
        .implications_for(&copy_target)
        .expect("immutable facts");
    let nonnull = [
        (x.clone(), Narrowing::NotNull),
        (y.clone(), Narrowing::NotNull),
    ];
    let null = [(x.clone(), Narrowing::Null), (y.clone(), Narrowing::Null)];
    assert_eq!(actual.on_true, nonnull);
    assert_eq!(actual.on_false, null);
    assert_eq!(actual.on_not_null, nonnull);
    assert_eq!(actual.on_null, null);
    record_local_implications::<InferenceWalk>(&mut ctx, change, init, true, true);
    assert!(ctx.refinements.implications_for(&change_target).is_none());
    assert!(!ctx.refinements.is_alias(&change_target));
    assert!(!ctx.refinements.is_alias(&copy_target));
}

#[test]
fn ruled_out_alias_records_distinct_local_and_captured_storage_candidates() {
    let source = r#"
        fun outer(input: Boolean) {
            var captured = input
            val modify = { captured = false }
            class Nested {
                fun use() {
                    var copy = captured
                    val change = { copy = false }
                    when(copy) { true -> 1 }
                }
            }
        }
    "#;
    let (mut fixture, sf) = TestDb::single_kotlin(source);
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
    let outer = context(db, sf, 0);
    let owner = outer.func;
    let captured = binding(&outer, "captured");
    let captures = Arc::new(compute_captured_mutated_locals(db, owner, &outer.bwsm));
    let nested = vlie_hir_queries::file_functions(db, sf)
        .into_iter()
        .find(|func| {
            vlie_hir_queries::function_body(db, *func)
                .body
                .exprs
                .iter()
                .any(|(_, e)| matches!(e, Expr::Match { .. }))
        })
        .expect("nested when body");
    let mut ctx = context_for_function(db, sf, nested);
    ctx.enclosing_captures.insert(owner, captures);
    let copy = binding(&ctx, "copy");
    let representative = NarrowTarget::Captured {
        owner,
        binding: captured,
    };
    let alias = NarrowTarget::Local(copy);
    let when = expr(&ctx, |e| matches!(e, Expr::Match { .. }));
    let Expr::Match { scrutinee, .. } = ctx.bwsm.body.exprs[when] else {
        panic!("when");
    };
    assert!(ctx.has_capture_candidates(owner, captured));
    assert!(ctx.has_capture_candidates(nested, copy));
    ctx.refinements.alias(&alias, &representative);
    assert_eq!(ctx.refinements.representative(&alias), representative);
    let excluded = Narrowing::NotEqualTo(WhenCase::Boolean(false));
    ctx.refinements
        .narrow_target(&representative, excluded.clone());
    record_ruled_out::<InferenceWalk>(&mut ctx, when, scrutinee);
    assert_eq!(ctx.ruled_out[&when].as_ref(), [excluded]);
    let candidates = &ctx.ruled_out_locals[&when];
    assert_eq!(candidates.len(), 2);
    assert_eq!((candidates[0].0, candidates[0].1), (nested, copy));
    assert_eq!((candidates[1].0, candidates[1].1), (owner, captured));
    for (_, _, read) in candidates {
        assert_eq!(read.body, nested);
        assert_eq!(read.expr, scrutinee);
        assert_eq!(read.scope, ctx.bwsm.scopes.scope_of(scrutinee));
        assert_eq!(read.at, ctx.expr_diagnostic_range(scrutinee).start());
        assert!(read.narrowed.is_none());
    }
    ctx.refinements.clear_target(&alias);
    record_ruled_out::<InferenceWalk>(&mut ctx, when, scrutinee);
    assert!(!ctx.ruled_out.contains_key(&when));
    assert!(!ctx.ruled_out_locals.contains_key(&when));
}

#[test]
fn implicit_invoke_of_captured_storage_uses_lexical_declared_type_and_current_fact() {
    let source = r#"
        fun f(initial: (() -> Unit)?) {
            var g = initial
            val change = { g = null }
            class Nested { fun use() = g() }
        }
    "#;
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let outer = context(db, sf, 0);
    let owner = outer.func;
    let g = binding(&outer, "g");
    let captures = Arc::new(compute_captured_mutated_locals(db, owner, &outer.bwsm));
    let nested = vlie_hir_queries::file_functions(db, sf)
        .into_iter()
        .find(|func| {
            vlie_hir_queries::function_body(db, *func)
                .body
                .exprs
                .iter()
                .any(|(_, e)| matches!(e, Expr::Call { method_name, .. } if method_name == "g"))
        })
        .expect("captured call body");
    let mut ctx = context_for_function(db, sf, nested);
    ctx.enclosing_captures.insert(owner, captures);
    let call = ctx.bwsm.body.body_expr.expect("call");
    ctx.live_pcla_ancestors.insert(
        owner,
        Arc::new(LivePclaFrame {
            bindings: Default::default(),
            receivers: Default::default(),
            class: nested.inner_class(db).expect("local class"),
            facts: Default::default(),
            aliases: Default::default(),
            implicit_params: None,
        }),
    );
    check_unsafe_implicit_invoke(&mut ctx, call, owner, g);
    assert!(ctx.in_progress.diagnostics.is_empty());
    assert!(ctx.in_progress.pending_local_smartcasts.is_empty());
    let declared = function_type(
        db,
        None,
        &[],
        Type::new_unit(db),
        false,
        Nullability::Nullable,
    );
    let narrowed = declared.with_top_nullability(db, Nullability::NotNull);
    let frame = ctx
        .live_pcla_ancestors
        .get_mut(&owner)
        .expect("capture frame");
    Arc::get_mut(frame)
        .expect("unique frame")
        .bindings
        .insert(g, declared);
    let target = NarrowTarget::Captured { owner, binding: g };
    ctx.refinements.narrow_target(&target, Narrowing::NotNull);
    check_unsafe_implicit_invoke(&mut ctx, call, owner, g);
    assert!(ctx.in_progress.diagnostics.is_empty());
    let pending = ctx
        .in_progress
        .pending_local_smartcasts
        .get(&call)
        .expect("captured demand");
    assert_eq!((pending.owner, pending.binding), (owner, g));
    assert_eq!(pending.declared, declared);
    assert_eq!(pending.narrowed, narrowed);
    assert_eq!(
        pending.kind,
        DiagnosticKind::KSmartcastImpossibleOnImplicitInvokeReceiver
    );
    assert_eq!(pending.read.body, nested);
    assert_eq!(pending.read.expr, call);
    assert_eq!(pending.read.narrowed, Some(narrowed));
}

#[test]
fn explicit_function_class_invocation_uses_same_null_and_capture_checks_as_function_type() {
    let source = "fun f(initial: Any) { var g = initial; val change = { g = 1 }; g() }";
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.add_kotlin("package kotlin\ninterface Function0<out R> { operator fun invoke(): R }");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let call = expr(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "g"),
    );
    let base = named(&ctx, "kotlin", "Any", Nullability::NotNull);
    let function_class = named(&ctx, "kotlin", "Function0", Nullability::NotNull);
    let TypeKind::Applied {
        base: function_owner,
        ..
    } = function_class.kind(db)
    else {
        panic!("function class");
    };
    let function = Type::new(
        db,
        TypeKind::Applied {
            base: *function_owner,
            outer: None,
            args: Box::new([TypeArg::Star]),
        },
        Nullability::NotNull,
    );
    let nullable_function = function.with_top_nullability(db, Nullability::Nullable);
    let owner = ctx.func;
    let g = binding(&ctx, "g");
    let target = NarrowTarget::Local(g);
    assert!(ctx.has_capture_candidates(owner, g));
    ctx.binding_types
        .insert(g, InferTy::Resolved(nullable_function));
    check_unsafe_implicit_invoke(&mut ctx, call, owner, g);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KUnsafeImplicitInvokeCall
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].range,
        ctx.expr_diagnostic_range(call)
    );
    ctx.in_progress.diagnostics.clear();
    ctx.binding_types.insert(g, InferTy::Resolved(base));
    ctx.refinements
        .narrow_target(&target, Narrowing::IsType(function));
    check_unsafe_implicit_invoke(&mut ctx, call, owner, g);
    let demand = ctx
        .in_progress
        .pending_local_smartcasts
        .get(&call)
        .expect("capture demand");
    assert_eq!(
        demand.kind,
        DiagnosticKind::KSmartcastImpossibleOnImplicitInvokeReceiver
    );
    assert_eq!(demand.declared, base);
    assert_eq!(demand.narrowed, function);
    assert!(ctx.in_progress.diagnostics.is_empty());
}
