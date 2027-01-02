// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `CalledOn` and `callee_narrow_target`.

use smol_str::SmolStr;
use vlie_hir_queries::{
    InnerClass, NarrowRoot, NarrowTarget, ParameterlessLambda, PropertyReceiver,
};
use vlie_inference_contract_attribution_kotlin::narrow_places::{
    CalledOn, callee_narrow_target, resolve_narrow_target,
};
use vlie_item_tree::{Name, PackageName};
use vlie_name_resolution::ResolvedName;
use vlie_type_model::Nullability;

use super::{
    StubWalk, attach_implicit_it, attach_lambda_receiver, binding_named, class_method_context,
    class_ty, find_all_calls, find_all_field_accesses, find_all_lambdas, find_path,
    inner_class_method_context, kotlin_fixture, top_level_fn_context,
    top_level_property_accessor_context,
};
use crate::common::{member_index_named, resolve_class};

fn assert_called_on_implicit<'db>(actual: Option<CalledOn<'db>>, expected: PropertyReceiver<'db>) {
    match actual {
        Some(CalledOn::Implicit(recv)) => assert_eq!(recv, expected),
        Some(CalledOn::Written) => {
            panic!("expected CalledOn::Implicit({expected:?}), got CalledOn::Written")
        }
        None => panic!("expected CalledOn::Implicit({expected:?}), got None"),
    }
}

#[test]
fn called_on_found_in_scope_resolves_member_extension_and_rejects_non_members() {
    let (db, sf) = kotlin_fixture(
        "package demo\n\
         open class Base { val baseFn: () -> Unit = {} }\n\
         class Sub : Base() {\n\
             val ownFn: () -> Unit = {}\n\
             fun insideSub(local: Any?) {\n\
                 ownFn()\n\
                 baseFn()\n\
             }\n\
         }\n\
         class Unrelated { val otherFn: () -> Unit = {} }\n\
         fun Sub.extOnSub() {\n\
             ownFn()\n\
             baseFn()\n\
             class LocalInExt {\n\
                 fun runInner() { baseFn() }\n\
             }\n\
         }\n\
         val Sub.propExt: Unit\n\
             get() = ownFn()\n\
         fun topFn() {}\n",
    );
    let base_tid = resolve_class(db.db(), "demo", "Base");
    let sub_tid = resolve_class(db.db(), "demo", "Sub");
    let unrelated_tid = resolve_class(db.db(), "demo", "Unrelated");
    let own_idx = member_index_named(db.db(), sub_tid, "ownFn");
    let base_idx = member_index_named(db.db(), base_tid, "baseFn");
    let other_idx = member_index_named(db.db(), unrelated_tid, "otherFn");

    // Inside `Sub.insideSub`: own and inherited `Member` both resolve to `Dispatch(Sub)`.
    let sub_ctx = class_method_context(db.db(), sf, "demo", "Sub", "insideSub");
    let local_b = binding_named(&sub_ctx, "local");
    assert_called_on_implicit(
        CalledOn::found_in_scope(
            &sub_ctx,
            &ResolvedName::Member {
                owner: sub_tid,
                member_index: own_idx,
            },
        ),
        PropertyReceiver::Dispatch(sub_tid),
    );
    assert_called_on_implicit(
        CalledOn::found_in_scope(
            &sub_ctx,
            &ResolvedName::Member {
                owner: base_tid,
                member_index: base_idx,
            },
        ),
        PropertyReceiver::Dispatch(sub_tid),
    );

    // Non-member `ResolvedName` variants return `None`.
    assert!(CalledOn::found_in_scope(&sub_ctx, &ResolvedName::Local(local_b)).is_none());
    assert!(
        CalledOn::found_in_scope(
            &sub_ctx,
            &ResolvedName::Captured {
                owner: sub_ctx.func,
                binding: local_b,
            }
        )
        .is_none()
    );
    assert!(CalledOn::found_in_scope(&sub_ctx, &ResolvedName::Type(sub_tid)).is_none());
    assert!(
        CalledOn::found_in_scope(
            &sub_ctx,
            &ResolvedName::TopLevelFn {
                file: sf.file_id(db.db()),
                item_index: 0,
            }
        )
        .is_none()
    );
    assert!(
        CalledOn::found_in_scope(
            &sub_ctx,
            &ResolvedName::Package(PackageName(Box::new([Name::new("demo")])))
        )
        .is_none()
    );
    assert!(
        CalledOn::found_in_scope(
            &sub_ctx,
            &ResolvedName::ScriptProperty {
                file: sf.file_id(db.db()),
                item_index: 0,
            }
        )
        .is_none()
    );
    assert!(CalledOn::found_in_scope(&sub_ctx, &ResolvedName::Error).is_none());

    // Inside `fun Sub.extOnSub()`: matching own (`Sub`) and inherited (`Base`) extension receivers
    // resolve to `PropertyReceiver::Extension(ext_ctx.func)`, while unrelated falls back to Dispatch.
    let ext_ctx = top_level_fn_context(db.db(), sf, "extOnSub");
    assert_called_on_implicit(
        CalledOn::found_in_scope(
            &ext_ctx,
            &ResolvedName::Extension {
                receiver: sub_tid,
                member_index: own_idx,
            },
        ),
        PropertyReceiver::Extension(ext_ctx.func),
    );
    assert_called_on_implicit(
        CalledOn::found_in_scope(
            &ext_ctx,
            &ResolvedName::Extension {
                receiver: base_tid,
                member_index: base_idx,
            },
        ),
        PropertyReceiver::Extension(ext_ctx.func),
    );
    assert_called_on_implicit(
        CalledOn::found_in_scope(
            &ext_ctx,
            &ResolvedName::Extension {
                receiver: unrelated_tid,
                member_index: other_idx,
            },
        ),
        PropertyReceiver::Dispatch(unrelated_tid),
    );

    // Inside a local class method declared inside `fun Sub.extOnSub()`:
    // `declared_extension` keys on `outermost_function`, i.e. `ext_ctx.func`.
    let inner_ext_ctx =
        inner_class_method_context(db.db(), sf, ext_ctx.func, InnerClass::Local(0), 0);
    assert_called_on_implicit(
        CalledOn::found_in_scope(
            &inner_ext_ctx,
            &ResolvedName::Extension {
                receiver: base_tid,
                member_index: base_idx,
            },
        ),
        PropertyReceiver::Extension(ext_ctx.func),
    );

    // Inside extension property getter `val Sub.propExt get() = ownFn()`.
    let getter_ctx = top_level_property_accessor_context(db.db(), sf, "propExt", false);
    assert_called_on_implicit(
        CalledOn::found_in_scope(
            &getter_ctx,
            &ResolvedName::Extension {
                receiver: sub_tid,
                member_index: own_idx,
            },
        ),
        PropertyReceiver::Extension(getter_ctx.func),
    );

    // Inside plain `fun topFn()`: `Extension` has no `declared_extension`, falls back to Dispatch.
    let plain_ctx = top_level_fn_context(db.db(), sf, "topFn");
    assert_called_on_implicit(
        CalledOn::found_in_scope(
            &plain_ctx,
            &ResolvedName::Extension {
                receiver: sub_tid,
                member_index: own_idx,
            },
        ),
        PropertyReceiver::Dispatch(sub_tid),
    );
}

#[test]
fn callee_narrow_target_handles_implicit_this_labeled_this_and_non_call_exprs() {
    let (db, sf) = kotlin_fixture(
        "package demo\n\
         class Host {\n\
             val fnProp: (() -> Unit)? = null\n\
             fun withHost(block: Host.() -> Unit) {}\n\
             fun Host.runAll() {\n\
                 fnProp()\n\
                 this.fnProp()\n\
                 this@Host.fnProp()\n\
                 this@runAll.fnProp()\n\
                 this@NoSuch.fnProp()\n\
                 withHost label@{\n\
                     this.fnProp()\n\
                     this@label.fnProp()\n\
                 }\n\
                 val plain = fnProp\n\
             }\n\
         }\n",
    );
    let mut ctx = class_method_context(db.db(), sf, "demo", "Host", "runAll");
    let host_tid = resolve_class(db.db(), "demo", "Host");
    let host_ty = class_ty(db.db(), "demo", "Host", Nullability::NotNull);
    let lambda = find_all_lambdas(&ctx)[0];
    let lambda_scope = attach_lambda_receiver(&mut ctx, lambda, host_ty);

    let calls = find_all_calls(&ctx, "fnProp");
    assert_eq!(calls.len(), 7);

    // Non-call expression always returns None for both `CalledOn` variants.
    let non_call = find_path(&ctx, "fnProp");
    assert_eq!(
        callee_narrow_target::<StubWalk>(&ctx, non_call, CalledOn::Written),
        None
    );
    assert_eq!(
        callee_narrow_target::<StubWalk>(
            &ctx,
            non_call,
            CalledOn::Implicit(PropertyReceiver::Dispatch(host_tid)),
        ),
        None
    );

    // Bare `fnProp()`: `CalledOn::Written` returns None; `CalledOn::Implicit` keys on receiver.
    assert_eq!(
        callee_narrow_target::<StubWalk>(&ctx, calls[0], CalledOn::Written),
        None
    );
    assert_eq!(
        callee_narrow_target::<StubWalk>(
            &ctx,
            calls[0],
            CalledOn::Implicit(PropertyReceiver::Dispatch(host_tid)),
        ),
        Some(NarrowTarget::Property {
            receiver: PropertyReceiver::Dispatch(host_tid),
            name: SmolStr::new("fnProp"),
        })
    );
    assert_eq!(
        callee_narrow_target::<StubWalk>(
            &ctx,
            calls[0],
            CalledOn::Implicit(PropertyReceiver::Extension(ctx.func)),
        ),
        Some(NarrowTarget::Property {
            receiver: PropertyReceiver::Extension(ctx.func),
            name: SmolStr::new("fnProp"),
        })
    );

    // `this.fnProp()` in `fun Host.runAll()` -> Extension receiver.
    assert_eq!(
        callee_narrow_target::<StubWalk>(&ctx, calls[1], CalledOn::Written),
        Some(NarrowTarget::Property {
            receiver: PropertyReceiver::Extension(ctx.func),
            name: SmolStr::new("fnProp"),
        })
    );
    // `this@Host.fnProp()` -> Dispatch(Host).
    assert_eq!(
        callee_narrow_target::<StubWalk>(&ctx, calls[2], CalledOn::Written),
        Some(NarrowTarget::Property {
            receiver: PropertyReceiver::Dispatch(host_tid),
            name: SmolStr::new("fnProp"),
        })
    );
    // `this@runAll.fnProp()` -> Extension(ctx.func).
    assert_eq!(
        callee_narrow_target::<StubWalk>(&ctx, calls[3], CalledOn::Written),
        Some(NarrowTarget::Property {
            receiver: PropertyReceiver::Extension(ctx.func),
            name: SmolStr::new("fnProp"),
        })
    );
    // `this@NoSuch.fnProp()` -> unresolved label -> None.
    assert_eq!(
        callee_narrow_target::<StubWalk>(&ctx, calls[4], CalledOn::Written),
        None
    );
    // Inside `withHost label@{ ... }`: `this.fnProp()` and `this@label.fnProp()` -> Lambda receiver.
    let expected_lambda = Some(NarrowTarget::Property {
        receiver: PropertyReceiver::Lambda {
            owner: ctx.func,
            scope: lambda_scope,
        },
        name: SmolStr::new("fnProp"),
    });
    assert_eq!(
        callee_narrow_target::<StubWalk>(&ctx, calls[5], CalledOn::Written),
        expected_lambda
    );
    assert_eq!(
        callee_narrow_target::<StubWalk>(&ctx, calls[6], CalledOn::Written),
        expected_lambda
    );
}

#[test]
fn callee_narrow_target_handles_qualified_safe_not_null_classifiers_it_and_matches_reads() {
    let (db, sf) = kotlin_fixture(
        "package demo\n\
         class Inner { val op: (() -> Unit)? = null }\n\
         class Box { val inner: Inner? = null; val op: (() -> Unit)? = null }\n\
         object Singleton { val op: (() -> Unit)? = null }\n\
         class Host {\n\
             companion object { val op: (() -> Unit)? = null }\n\
             val box: Box? = null\n\
             fun makeBox(): Box = Box()\n\
             fun check(b: Box?, raw: Any?) {\n\
                 b.op()\n\
                 b.inner.op()\n\
                 b?.op()\n\
                 b?.inner?.op()\n\
                 b!!.op()\n\
                 this!!.op()\n\
                 this.box.op()\n\
                 Singleton.op()\n\
                 Host.op()\n\
                 val lam = { it.op() }\n\
                 makeBox().op()\n\
                 (raw as? Box)?.op()\n\
                 val refLocal = b.op\n\
                 val refChain = b.inner.op\n\
                 val refObj = Singleton.op\n\
             }\n\
         }\n",
    );
    let mut ctx = class_method_context(db.db(), sf, "demo", "Host", "check");
    let host_tid = resolve_class(db.db(), "demo", "Host");
    let singleton_tid = resolve_class(db.db(), "demo", "Singleton");
    let box_ty = class_ty(db.db(), "demo", "Box", Nullability::NotNull);
    let b_binding = binding_named(&ctx, "b");

    let lambda = find_all_lambdas(&ctx)[0];
    attach_implicit_it(&mut ctx, lambda, Some(box_ty));

    let calls = find_all_calls(&ctx, "op");
    assert_eq!(calls.len(), 12);

    let expected_b_op = Some(NarrowTarget::Qualified {
        root: Box::new(NarrowRoot::Local(b_binding)),
        segments: Box::new([SmolStr::new("op")]),
    });
    let expected_b_inner_op = Some(NarrowTarget::Qualified {
        root: Box::new(NarrowRoot::Local(b_binding)),
        segments: Box::new([SmolStr::new("inner"), SmolStr::new("op")]),
    });

    // `b.op()`, `b?.op()`, and `b!!.op()` all yield `Qualified { Local(b), ["op"] }`.
    assert_eq!(
        callee_narrow_target::<StubWalk>(&ctx, calls[0], CalledOn::Written),
        expected_b_op
    );
    assert_eq!(
        callee_narrow_target::<StubWalk>(&ctx, calls[2], CalledOn::Written),
        expected_b_op
    );
    assert_eq!(
        callee_narrow_target::<StubWalk>(&ctx, calls[4], CalledOn::Written),
        expected_b_op
    );

    // `b.inner.op()` and `b?.inner?.op()` both yield `Qualified { Local(b), ["inner", "op"] }`.
    assert_eq!(
        callee_narrow_target::<StubWalk>(&ctx, calls[1], CalledOn::Written),
        expected_b_inner_op
    );
    assert_eq!(
        callee_narrow_target::<StubWalk>(&ctx, calls[3], CalledOn::Written),
        expected_b_inner_op
    );

    // `this!!.op()` unwraps `NotNullAssert` to `This`, collapsing into `Property { Dispatch(Host), "op" }`.
    assert_eq!(
        callee_narrow_target::<StubWalk>(&ctx, calls[5], CalledOn::Written),
        Some(NarrowTarget::Property {
            receiver: PropertyReceiver::Dispatch(host_tid),
            name: SmolStr::new("op"),
        })
    );

    // `this.box.op()` roots at `Property { Dispatch(Host), "box" }`.
    assert_eq!(
        callee_narrow_target::<StubWalk>(&ctx, calls[6], CalledOn::Written),
        Some(NarrowTarget::Qualified {
            root: Box::new(NarrowRoot::Property {
                receiver: PropertyReceiver::Dispatch(host_tid),
                name: SmolStr::new("box"),
            }),
            segments: Box::new([SmolStr::new("op")]),
        })
    );

    // `Singleton.op()` -> `Property { Dispatch(Singleton), "op" }`.
    for (id, expr) in ctx.bwsm.body.exprs.iter() {
        if let vlie_hir_queries::Expr::Path(p) = expr
            && p.segments.len() == 1
        {
            match p.segments[0].as_str() {
                "Singleton" => {
                    ctx.in_progress
                        .path_resolutions
                        .insert(id, ResolvedName::Type(singleton_tid));
                }
                "Host" => {
                    ctx.in_progress
                        .path_resolutions
                        .insert(id, ResolvedName::Type(host_tid));
                }
                _ => {}
            }
        }
    }
    let expected_singleton_op = Some(NarrowTarget::Property {
        receiver: PropertyReceiver::Dispatch(singleton_tid),
        name: SmolStr::new("op"),
    });
    assert_eq!(
        callee_narrow_target::<StubWalk>(&ctx, calls[7], CalledOn::Written),
        expected_singleton_op
    );

    // `Host.op()` -> `Property { Classifier(Host), "op" }`.
    assert_eq!(
        callee_narrow_target::<StubWalk>(&ctx, calls[8], CalledOn::Written),
        Some(NarrowTarget::Property {
            receiver: PropertyReceiver::Classifier(host_tid),
            name: SmolStr::new("op"),
        })
    );

    // `it.op()` -> `Qualified { ImplicitIt(lambda), ["op"] }`.
    assert_eq!(
        callee_narrow_target::<StubWalk>(&ctx, calls[9], CalledOn::Written),
        Some(NarrowTarget::Qualified {
            root: Box::new(NarrowRoot::ImplicitIt(ParameterlessLambda::Own(lambda))),
            segments: Box::new([SmolStr::new("op")]),
        })
    );

    // `makeBox().op()` and `(raw as? Box)?.op()` have non-narrowable receivers -> None.
    assert_eq!(
        callee_narrow_target::<StubWalk>(&ctx, calls[10], CalledOn::Written),
        None
    );
    assert_eq!(
        callee_narrow_target::<StubWalk>(&ctx, calls[11], CalledOn::Written),
        None
    );

    // Verify exact canonical agreement with `resolve_narrow_target` on corresponding property reads.
    let op_reads = find_all_field_accesses(&ctx, "op");
    assert_eq!(op_reads.len(), 3);
    assert_eq!(
        callee_narrow_target::<StubWalk>(&ctx, calls[0], CalledOn::Written),
        resolve_narrow_target::<StubWalk>(&ctx, op_reads[0])
    );
    assert_eq!(
        callee_narrow_target::<StubWalk>(&ctx, calls[1], CalledOn::Written),
        resolve_narrow_target::<StubWalk>(&ctx, op_reads[1])
    );
    assert_eq!(
        callee_narrow_target::<StubWalk>(&ctx, calls[7], CalledOn::Written),
        resolve_narrow_target::<StubWalk>(&ctx, op_reads[2])
    );
}
