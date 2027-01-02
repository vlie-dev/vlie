// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `root_binding`, `identity_unstable`, `unstable_alias`, and
//! capture-aware `resolve_fact_target`.

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_hir_queries::{
    Expr, InnerClass, NarrowRoot, NarrowTarget, ParameterlessLambda, PropertyReceiver,
};
use vlie_inference_contract_attribution_kotlin::narrow_places::{
    identity_unstable, resolve_fact_target, root_binding, unstable_alias,
};
use vlie_type_model::Nullability;

use super::{
    StubWalk, binding_named, class_ty, find_all_field_accesses, find_all_lambdas, find_all_paths,
    find_field_access, find_path, inner_class_method_context, kotlin_fixture, top_level_fn_context,
};
use crate::common::{find_all_exprs_sorted, find_expr, resolve_class};

#[test]
fn root_binding_extracts_local_and_captured_roots_and_ignores_others() {
    let (db, sf) = kotlin_fixture(
        "package demo\n\
         class Box { val x: Any? = null }\n\
         fun outer(a: Any?) {\n\
             val b = a\n\
             val lam = { it }\n\
             class Inner {\n\
                 fun read(): Any? = b\n\
             }\n\
         }\n",
    );
    let outer_ctx = top_level_fn_context(db.db(), sf, "outer");
    let box_tid = resolve_class(db.db(), "demo", "Box");
    let a_binding = binding_named(&outer_ctx, "a");
    let b_binding = binding_named(&outer_ctx, "b");
    let lambda = find_all_lambdas(&outer_ctx)[0];

    let inner_ctx =
        inner_class_method_context(db.db(), sf, outer_ctx.func, InnerClass::Local(0), 0);

    // Direct Local and Captured targets.
    assert_eq!(
        root_binding(&outer_ctx, &NarrowTarget::Local(a_binding)),
        Some((outer_ctx.func, a_binding))
    );
    assert_eq!(
        root_binding(
            &inner_ctx,
            &NarrowTarget::Captured {
                owner: outer_ctx.func,
                binding: b_binding,
            }
        ),
        Some((outer_ctx.func, b_binding))
    );

    // Qualified targets rooted at Local or Captured.
    let qual_local = NarrowTarget::Qualified {
        root: Box::new(NarrowRoot::Local(a_binding)),
        segments: Box::new([SmolStr::new("x"), SmolStr::new("y")]),
    };
    assert_eq!(
        root_binding(&outer_ctx, &qual_local),
        Some((outer_ctx.func, a_binding))
    );

    let qual_captured = NarrowTarget::Qualified {
        root: Box::new(NarrowRoot::Captured {
            owner: outer_ctx.func,
            binding: b_binding,
        }),
        segments: Box::new([SmolStr::new("x")]),
    };
    assert_eq!(
        root_binding(&inner_ctx, &qual_captured),
        Some((outer_ctx.func, b_binding))
    );

    // Non-binding roots (ImplicitIt, Property, Receiver) and qualified chains over them return None.
    let it_target = NarrowTarget::ImplicitIt(ParameterlessLambda::Own(lambda));
    let prop_target = NarrowTarget::Property {
        receiver: PropertyReceiver::Dispatch(box_tid),
        name: SmolStr::new("x"),
    };
    let recv_target = NarrowTarget::Receiver(PropertyReceiver::Dispatch(box_tid));

    assert_eq!(root_binding(&outer_ctx, &it_target), None);
    assert_eq!(root_binding(&outer_ctx, &prop_target), None);
    assert_eq!(root_binding(&outer_ctx, &recv_target), None);

    let qual_it = NarrowTarget::qualified(it_target, [SmolStr::new("x")]);
    let qual_prop = NarrowTarget::qualified(prop_target, [SmolStr::new("y")]);
    let qual_recv = NarrowTarget::Qualified {
        root: Box::new(NarrowRoot::Receiver(PropertyReceiver::Dispatch(box_tid))),
        segments: Box::new([SmolStr::new("x")]),
    };
    assert_eq!(root_binding(&outer_ctx, &qual_it), None);
    assert_eq!(root_binding(&outer_ctx, &qual_prop), None);
    assert_eq!(root_binding(&outer_ctx, &qual_recv), None);
}

#[test]
fn identity_unstable_is_false_for_non_bindings_and_non_captured_locals() {
    let (db, sf) = kotlin_fixture(
        "package demo\n\
         class Box { val x: Any? = null }\n\
         fun plain(arg: Any?) {\n\
             val imm: Any? = arg\n\
             var localMut: Any? = imm\n\
             localMut = \"next\"\n\
             val r1 = imm\n\
             val r2 = localMut\n\
         }\n",
    );
    let ctx = top_level_fn_context(db.db(), sf, "plain");
    let box_tid = resolve_class(db.db(), "demo", "Box");
    let imm_b = binding_named(&ctx, "imm");
    let mut_b = binding_named(&ctx, "localMut");

    let r1_expr = find_all_paths(&ctx, "imm")[1];
    let r2_expr = find_all_paths(&ctx, "localMut")[1];

    // Local `val` and outer-only reassigned `var` have no capturing writes.
    assert!(!identity_unstable(
        &ctx,
        r1_expr,
        &NarrowTarget::Local(imm_b)
    ));
    assert!(!identity_unstable(
        &ctx,
        r2_expr,
        &NarrowTarget::Local(mut_b)
    ));

    // Non-binding places always report false.
    let prop = NarrowTarget::Property {
        receiver: PropertyReceiver::Dispatch(box_tid),
        name: SmolStr::new("x"),
    };
    let recv = NarrowTarget::Receiver(PropertyReceiver::Dispatch(box_tid));
    assert!(!identity_unstable(&ctx, r1_expr, &prop));
    assert!(!identity_unstable(&ctx, r1_expr, &recv));
}

#[test]
fn identity_unstable_tracks_position_relative_to_escaping_and_in_place_closures() {
    let (db, sf) = kotlin_fixture(
        "package demo\n\
         fun runLater(block: () -> Unit) {}\n\
         fun check() {\n\
             var x: Any? = \"init\"\n\
             val before = x\n\
             runLater {\n\
                 val inside = x\n\
                 x = \"changed\"\n\
             }\n\
             val after = x\n\
         }\n",
    );
    let mut ctx = top_level_fn_context(db.db(), sf, "check");
    let x_b = binding_named(&ctx, "x");
    let target = NarrowTarget::Local(x_b);
    let lambda = find_all_lambdas(&ctx)[0];

    let x_paths = find_all_paths(&ctx, "x");
    // `before = x`, `inside = x`, `x = "changed"` (target), `after = x`.
    assert_eq!(x_paths.len(), 4);
    let before_read = x_paths[0];
    let inside_read = x_paths[1];
    let after_read = x_paths[3];

    // With an escaping closure: read before closure is stable, inside & after are unstable.
    assert!(!identity_unstable(&ctx, before_read, &target));
    assert!(identity_unstable(&ctx, inside_read, &target));
    assert!(identity_unstable(&ctx, after_read, &target));

    // Once the closure is classified as running in place, every read becomes stable.
    ctx.in_place_closures.insert(lambda);
    assert!(!identity_unstable(&ctx, before_read, &target));
    assert!(!identity_unstable(&ctx, inside_read, &target));
    assert!(!identity_unstable(&ctx, after_read, &target));
}

#[test]
fn identity_unstable_for_nested_closures_requires_every_enclosing_lambda_in_place() {
    let (db, sf) = kotlin_fixture(
        "package demo\n\
         fun runBlock(block: () -> Unit) {}\n\
         fun nested() {\n\
             var v: Any? = null\n\
             runBlock {\n\
                 runBlock {\n\
                     v = \"deep\"\n\
                 }\n\
             }\n\
             val after = v\n\
         }\n",
    );
    let mut ctx = top_level_fn_context(db.db(), sf, "nested");
    let v_b = binding_named(&ctx, "v");
    let target = NarrowTarget::Local(v_b);
    let lambdas = find_all_lambdas(&ctx);
    assert_eq!(lambdas.len(), 2);
    let outer_lambda = lambdas[0];
    let inner_lambda = lambdas[1];

    let v_paths = find_all_paths(&ctx, "v");
    let after_read = *v_paths.last().expect("expected read after nested closures");

    // Neither in place -> unstable.
    assert!(identity_unstable(&ctx, after_read, &target));

    // Only outer in place (inner still escapes) -> still unstable.
    ctx.in_place_closures.insert(outer_lambda);
    assert!(identity_unstable(&ctx, after_read, &target));

    // Only inner in place (outer still escapes) -> still unstable.
    ctx.in_place_closures.remove(&outer_lambda);
    ctx.in_place_closures.insert(inner_lambda);
    assert!(identity_unstable(&ctx, after_read, &target));

    // Both in place -> stable!
    ctx.in_place_closures.insert(outer_lambda);
    assert!(!identity_unstable(&ctx, after_read, &target));
}

#[test]
fn identity_unstable_rejects_both_type_preserving_and_type_breaking_closure_writes() {
    let (db, sf) = kotlin_fixture(
        "package demo\n\
         fun defer(block: () -> Unit) {}\n\
         fun check() {\n\
             var s: Any? = \"first\"\n\
             defer {\n\
                 s = \"second\"\n\
             }\n\
             val readAfter = s\n\
         }\n",
    );
    let mut ctx = top_level_fn_context(db.db(), sf, "check");
    let s_b = binding_named(&ctx, "s");
    let target = NarrowTarget::Local(s_b);
    let assign_expr = find_expr(&ctx, |e| matches!(e, Expr::Assign { .. }));
    let s_paths = find_all_paths(&ctx, "s");
    let read_after = *s_paths.last().expect("expected trailing read of `s`");

    let str_ty = class_ty(db.db(), "kotlin", "String", Nullability::NotNull);
    let int_ty = class_ty(db.db(), "kotlin", "Int", Nullability::NotNull);

    // Type-preserving write (String -> String): identity is STILL unstable because
    // `identity_unstable` passes `narrowed: None` and excludes every capturing write.
    ctx.captured_mutable_locals
        .record_type(ctx.func, assign_expr, Some(str_ty));
    assert!(identity_unstable(&ctx, read_after, &target));

    // Type-breaking write (Int): also unstable.
    ctx.captured_mutable_locals
        .record_type(ctx.func, assign_expr, Some(int_ty));
    assert!(identity_unstable(&ctx, read_after, &target));

    // Unknown write type: also unstable.
    ctx.captured_mutable_locals
        .record_type(ctx.func, assign_expr, None);
    assert!(identity_unstable(&ctx, read_after, &target));
}

#[test]
fn identity_unstable_detects_later_outer_write_inside_escaping_closure() {
    let (db, sf) = kotlin_fixture(
        "package demo\n\
         fun defer(block: () -> Unit) {}\n\
         fun check() {\n\
             var x: Any? = \"a\"\n\
             val beforeOutside = x\n\
             defer {\n\
                 val insideClosure = x\n\
             }\n\
             x = \"b\"\n\
         }\n",
    );
    let mut ctx = top_level_fn_context(db.db(), sf, "check");
    let x_b = binding_named(&ctx, "x");
    let target = NarrowTarget::Local(x_b);
    let lambda = find_all_lambdas(&ctx)[0];

    let x_paths = find_all_paths(&ctx, "x");
    // `beforeOutside = x`, `insideClosure = x`, `x = "b"`.
    assert_eq!(x_paths.len(), 3);
    let outside_read = x_paths[0];
    let inside_read = x_paths[1];

    // Outside read before reassignment is stable; read inside escaping closure can run after `x = "b"`.
    assert!(!identity_unstable(&ctx, outside_read, &target));
    assert!(identity_unstable(&ctx, inside_read, &target));

    // Marking the closure in-place proves it finishes before `x = "b"`, restoring stability.
    ctx.in_place_closures.insert(lambda);
    assert!(!identity_unstable(&ctx, inside_read, &target));
}

#[test]
fn identity_unstable_tracks_earlier_escaping_closure_when_later_closure_writes() {
    let (db, sf) = kotlin_fixture(
        "package demo\n\
         fun defer(block: () -> Unit) {}\n\
         fun check() {\n\
             var x: Any? = \"a\"\n\
             defer {\n\
                 val inFirst = x\n\
             }\n\
             defer {\n\
                 x = \"b\"\n\
             }\n\
         }\n",
    );
    let mut ctx = top_level_fn_context(db.db(), sf, "check");
    let x_b = binding_named(&ctx, "x");
    let target = NarrowTarget::Local(x_b);
    let lambdas = find_all_lambdas(&ctx);
    assert_eq!(lambdas.len(), 2);
    let reader_lambda = lambdas[0];
    let writer_lambda = lambdas[1];

    let in_first_read = find_all_paths(&ctx, "x")[0];

    // Both lambdas escape: the first closure could execute after the second mutates `x`.
    assert!(identity_unstable(&ctx, in_first_read, &target));

    // If the reader runs in place before the writer is even created, the read is stable.
    ctx.in_place_closures.insert(reader_lambda);
    assert!(!identity_unstable(&ctx, in_first_read, &target));

    // If only the writer runs in place and the reader escapes, `x` has no escaping writes
    // — wait: the writer still acts as a later write after the reader's creation!
    ctx.in_place_closures.remove(&reader_lambda);
    ctx.in_place_closures.insert(writer_lambda);
    assert!(identity_unstable(&ctx, in_first_read, &target));

    // Both in place: completely sequential and stable.
    ctx.in_place_closures.insert(reader_lambda);
    assert!(!identity_unstable(&ctx, in_first_read, &target));
}

#[test]
fn identity_unstable_tracks_compound_assign_and_increment_writes_in_closure() {
    let (db, sf) = kotlin_fixture(
        "package demo\n\
         fun defer(block: () -> Unit) {}\n\
         fun check() {\n\
             var a = 1\n\
             var b = 1\n\
             defer {\n\
                 a += 1\n\
                 b++\n\
             }\n\
             val ra = a\n\
             val rb = b\n\
         }\n",
    );
    let mut ctx = top_level_fn_context(db.db(), sf, "check");
    let a_b = binding_named(&ctx, "a");
    let b_b = binding_named(&ctx, "b");
    let lambda = find_all_lambdas(&ctx)[0];

    let ra = *find_all_paths(&ctx, "a")
        .last()
        .expect("expected read of a");
    let rb = *find_all_paths(&ctx, "b")
        .last()
        .expect("expected read of b");

    assert!(identity_unstable(&ctx, ra, &NarrowTarget::Local(a_b)));
    assert!(identity_unstable(&ctx, rb, &NarrowTarget::Local(b_b)));

    ctx.in_place_closures.insert(lambda);
    assert!(!identity_unstable(&ctx, ra, &NarrowTarget::Local(a_b)));
    assert!(!identity_unstable(&ctx, rb, &NarrowTarget::Local(b_b)));
}

#[test]
fn identity_unstable_propagates_through_qualified_paths_and_captured_outer_locals() {
    let (db, sf) = kotlin_fixture(
        "package demo\n\
         class Box { val value: Any? = null }\n\
         fun defer(block: () -> Unit) {}\n\
         fun outer() {\n\
             var box = Box()\n\
             var stable = Box()\n\
             defer { box = Box() }\n\
             val afterQual = box.value\n\
             val afterStable = stable.value\n\
             class Inner {\n\
                 fun inspect() {\n\
                     val r1 = box\n\
                     val r2 = box.value\n\
                     val r3 = stable\n\
                 }\n\
             }\n\
         }\n",
    );
    let mut outer_ctx = top_level_fn_context(db.db(), sf, "outer");
    let box_b = binding_named(&outer_ctx, "box");
    let stable_b = binding_named(&outer_ctx, "stable");
    let lambda = find_all_lambdas(&outer_ctx)[0];

    let outer_values = find_all_field_accesses(&outer_ctx, "value");
    assert_eq!(outer_values.len(), 2);

    let qual_box = NarrowTarget::Qualified {
        root: Box::new(NarrowRoot::Local(box_b)),
        segments: Box::new([SmolStr::new("value")]),
    };
    let qual_stable = NarrowTarget::Qualified {
        root: Box::new(NarrowRoot::Local(stable_b)),
        segments: Box::new([SmolStr::new("value")]),
    };

    assert!(identity_unstable(&outer_ctx, outer_values[0], &qual_box));
    assert!(!identity_unstable(
        &outer_ctx,
        outer_values[1],
        &qual_stable
    ));

    // Inside `Inner.inspect`, captured `box` checks `enclosing_captures`.
    let mut inner_ctx =
        inner_class_method_context(db.db(), sf, outer_ctx.func, InnerClass::Local(0), 0);
    let cap_box = NarrowTarget::Captured {
        owner: outer_ctx.func,
        binding: box_b,
    };
    let cap_box_qual = NarrowTarget::Qualified {
        root: Box::new(NarrowRoot::Captured {
            owner: outer_ctx.func,
            binding: box_b,
        }),
        segments: Box::new([SmolStr::new("value")]),
    };
    let cap_stable = NarrowTarget::Captured {
        owner: outer_ctx.func,
        binding: stable_b,
    };
    let inner_r1 = find_path(&inner_ctx, "box");
    let inner_r2 = find_field_access(&inner_ctx, "value");
    let inner_r3 = find_path(&inner_ctx, "stable");

    // Without `enclosing_captures` populated, captured reads report false.
    assert!(!identity_unstable(&inner_ctx, inner_r1, &cap_box));

    // With `enclosing_captures` supplied from outer body, captured `box` & `box.value` are unstable.
    inner_ctx.enclosing_captures.insert(
        outer_ctx.func,
        Arc::new(outer_ctx.captured_mutable_locals.clone()),
    );
    assert!(identity_unstable(&inner_ctx, inner_r1, &cap_box));
    assert!(identity_unstable(&inner_ctx, inner_r2, &cap_box_qual));
    assert!(!identity_unstable(&inner_ctx, inner_r3, &cap_stable));

    // Marking the outer lambda in-place clears the outer qualified read's instability.
    outer_ctx.in_place_closures.insert(lambda);
    assert!(!identity_unstable(&outer_ctx, outer_values[0], &qual_box));
}

#[test]
fn unstable_alias_and_resolve_fact_target_gate_captured_copies_but_not_non_aliases() {
    let (db, sf) = kotlin_fixture(
        "package demo\n\
         class Box { val inner: Any? = null }\n\
         fun defer(block: () -> Unit) {}\n\
         fun check(orig: Box) {\n\
             var copy: Box = orig\n\
             var plain: Box = orig\n\
             defer {\n\
                 copy = orig\n\
                 plain = orig\n\
             }\n\
             val rCopy = copy\n\
             val rCopyInner = copy.inner\n\
             val rPlain = plain\n\
             val rPlainInner = plain.inner\n\
         }\n",
    );
    let mut ctx = top_level_fn_context(db.db(), sf, "check");
    let orig_b = binding_named(&ctx, "orig");
    let copy_b = binding_named(&ctx, "copy");
    let plain_b = binding_named(&ctx, "plain");
    let lambda = find_all_lambdas(&ctx)[0];

    let orig_t = NarrowTarget::Local(orig_b);
    let copy_t = NarrowTarget::Local(copy_b);
    let plain_t = NarrowTarget::Local(plain_b);
    let copy_inner_t = NarrowTarget::Qualified {
        root: Box::new(NarrowRoot::Local(copy_b)),
        segments: Box::new([SmolStr::new("inner")]),
    };
    let plain_inner_t = NarrowTarget::Qualified {
        root: Box::new(NarrowRoot::Local(plain_b)),
        segments: Box::new([SmolStr::new("inner")]),
    };

    // Only `copy` is aliased to `orig`; `plain` is NOT an alias.
    ctx.refinements.alias(&copy_t, &orig_t);

    let copy_paths = find_all_paths(&ctx, "copy");
    let plain_paths = find_all_paths(&ctx, "plain");
    let inner_accesses = find_all_field_accesses(&ctx, "inner");
    assert_eq!(inner_accesses.len(), 2);

    // After the escaping closure: `copy_paths[0]` is in `copy = orig`, `copy_paths[1]` is `rCopy = copy`.
    let r_copy = copy_paths[1];
    let r_copy_inner = inner_accesses[0];
    let r_plain = plain_paths[1];
    let r_plain_inner = inner_accesses[1];

    // `copy` is an alias AND identity-unstable -> `unstable_alias` is true, `resolve_fact_target` is None.
    assert!(unstable_alias(&ctx, r_copy, &copy_t));
    assert!(unstable_alias(&ctx, r_copy_inner, &copy_inner_t));
    assert_eq!(resolve_fact_target::<StubWalk>(&ctx, r_copy), None);
    assert_eq!(resolve_fact_target::<StubWalk>(&ctx, r_copy_inner), None);

    // `plain` is NOT an alias, even though it IS identity-unstable -> still records candidate facts!
    assert!(identity_unstable(&ctx, r_plain, &plain_t));
    assert!(!unstable_alias(&ctx, r_plain, &plain_t));
    assert!(!unstable_alias(&ctx, r_plain_inner, &plain_inner_t));
    assert_eq!(
        resolve_fact_target::<StubWalk>(&ctx, r_plain),
        Some(plain_t)
    );
    assert_eq!(
        resolve_fact_target::<StubWalk>(&ctx, r_plain_inner),
        Some(plain_inner_t)
    );

    // Marking the closure in-place makes `copy` stable again, resolving to representative `orig`.
    ctx.in_place_closures.insert(lambda);
    assert!(!unstable_alias(&ctx, r_copy, &copy_t));
    assert!(!unstable_alias(&ctx, r_copy_inner, &copy_inner_t));
    assert_eq!(resolve_fact_target::<StubWalk>(&ctx, r_copy), Some(orig_t));
    assert_eq!(
        resolve_fact_target::<StubWalk>(&ctx, r_copy_inner),
        Some(NarrowTarget::Qualified {
            root: Box::new(NarrowRoot::Local(orig_b)),
            segments: Box::new([SmolStr::new("inner")]),
        })
    );
}

#[test]
fn closure_detached_alias_stays_unstable_while_direct_reassignment_clears_alias_flag() {
    let (db, sf) = kotlin_fixture(
        "package demo\n\
         class Box { val inner: Any? = null }\n\
         fun defer(block: () -> Unit) {}\n\
         fun check(orig: Box) {\n\
             var closureCopy: Box = orig\n\
             var directCopy: Box = orig\n\
             defer {\n\
                 closureCopy = orig\n\
                 directCopy = orig\n\
             }\n\
             val r1 = closureCopy\n\
             val r2 = closureCopy.inner\n\
             val r3 = directCopy\n\
             val r4 = directCopy.inner\n\
         }\n",
    );
    let mut ctx = top_level_fn_context(db.db(), sf, "check");
    let orig_b = binding_named(&ctx, "orig");
    let closure_b = binding_named(&ctx, "closureCopy");
    let direct_b = binding_named(&ctx, "directCopy");
    let lambda = find_all_lambdas(&ctx)[0];

    let orig_t = NarrowTarget::Local(orig_b);
    let closure_t = NarrowTarget::Local(closure_b);
    let direct_t = NarrowTarget::Local(direct_b);

    ctx.refinements.alias(&closure_t, &orig_t);
    ctx.refinements.alias(&direct_t, &orig_t);

    // Closure write detaches `closureCopy` via `clear_dependent_targets`, preserving closure-detached flag.
    ctx.refinements.clear_dependent_targets(&closure_t);
    assert!(!ctx.refinements.is_alias(&closure_t));
    assert!(ctx.refinements.is_alias_or_closure_detached(&closure_t));

    // Ordinary write detaches `directCopy` via `clear_target`, clearing alias status completely.
    ctx.refinements.clear_target(&direct_t);
    assert!(!ctx.refinements.is_alias(&direct_t));
    assert!(!ctx.refinements.is_alias_or_closure_detached(&direct_t));

    let closure_reads = find_all_paths(&ctx, "closureCopy");
    let direct_reads = find_all_paths(&ctx, "directCopy");
    let inners = find_all_field_accesses(&ctx, "inner");
    assert_eq!(inners.len(), 2);

    let r1 = closure_reads[1];
    let r2 = inners[0];
    let r3 = direct_reads[1];
    let r4 = inners[1];

    // Closure-detached unstable copy cannot establish facts about itself or its members.
    assert!(unstable_alias(&ctx, r1, &closure_t));
    assert_eq!(resolve_fact_target::<StubWalk>(&ctx, r1), None);
    assert_eq!(resolve_fact_target::<StubWalk>(&ctx, r2), None);

    // Directly reassigned copy is no longer an alias or closure-detached -> can record facts on itself.
    assert!(!unstable_alias(&ctx, r3, &direct_t));
    assert_eq!(resolve_fact_target::<StubWalk>(&ctx, r3), Some(direct_t));
    assert_eq!(
        resolve_fact_target::<StubWalk>(&ctx, r4),
        Some(NarrowTarget::Qualified {
            root: Box::new(NarrowRoot::Local(direct_b)),
            segments: Box::new([SmolStr::new("inner")]),
        })
    );

    // Once the closure is marked in-place, the closure-detached copy becomes stable and names itself.
    ctx.in_place_closures.insert(lambda);
    assert!(!unstable_alias(&ctx, r1, &closure_t));
    assert_eq!(resolve_fact_target::<StubWalk>(&ctx, r1), Some(closure_t));
    assert_eq!(
        resolve_fact_target::<StubWalk>(&ctx, r2),
        Some(NarrowTarget::Qualified {
            root: Box::new(NarrowRoot::Local(closure_b)),
            segments: Box::new([SmolStr::new("inner")]),
        })
    );
}

#[test]
fn alias_read_before_escaping_closure_remains_stable_fact_target() {
    let (db, sf) = kotlin_fixture(
        "package demo\n\
         class Box { val inner: Any? = null }\n\
         fun defer(block: () -> Unit) {}\n\
         fun check(orig: Box) {\n\
             var copy: Box = orig\n\
             val before = copy\n\
             val beforeProp = copy.inner\n\
             defer {\n\
                 copy = orig\n\
             }\n\
             val after = copy\n\
             val afterProp = copy.inner\n\
         }\n",
    );
    let mut ctx = top_level_fn_context(db.db(), sf, "check");
    let orig_b = binding_named(&ctx, "orig");
    let copy_b = binding_named(&ctx, "copy");
    let orig_t = NarrowTarget::Local(orig_b);
    let copy_t = NarrowTarget::Local(copy_b);
    ctx.refinements.alias(&copy_t, &orig_t);

    let copy_paths = find_all_paths(&ctx, "copy");
    // before (`copy`), beforeProp (`copy`), defer (`copy = orig`), after (`copy`), afterProp (`copy`).
    assert_eq!(copy_paths.len(), 5);
    let inner_accesses = find_all_field_accesses(&ctx, "inner");
    assert_eq!(inner_accesses.len(), 2);

    // Before closure: alias is stable and resolves to `orig` / `orig.inner`.
    assert!(!unstable_alias(&ctx, copy_paths[0], &copy_t));
    assert_eq!(
        resolve_fact_target::<StubWalk>(&ctx, copy_paths[0]),
        Some(orig_t)
    );
    assert_eq!(
        resolve_fact_target::<StubWalk>(&ctx, inner_accesses[0]),
        Some(NarrowTarget::Qualified {
            root: Box::new(NarrowRoot::Local(orig_b)),
            segments: Box::new([SmolStr::new("inner")]),
        })
    );

    // After closure: alias is unstable and suppressed from establishing facts.
    let assign_count = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Assign { .. })).len();
    assert_eq!(assign_count, 1);
    assert!(unstable_alias(&ctx, copy_paths[3], &copy_t));
    assert_eq!(resolve_fact_target::<StubWalk>(&ctx, copy_paths[3]), None);
    assert_eq!(
        resolve_fact_target::<StubWalk>(&ctx, inner_accesses[1]),
        None
    );
}
