// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-inference-bodies/src/walk/resolve/tests.rs`.

// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::prelude::*;
use vlie_hir_queries::{FunctionLoc, InnerClass, InnerMember, InnerStep};
use vlie_test_mocks::TestDb;

use crate::infer_compat::capture_fixtures::{MutualCaptures, mutual_db};
use crate::infer_compat::walk::resolve::*;

#[test]
fn projecting_mutually_bounded_captures_meets_each_once() {
    let (db, file) = mutual_db();
    let db = db.db();
    let captures = MutualCaptures::at(db, file, CaptureSite::Receiver);
    let view = captures.view;
    let para = captures.applied("Para", [TypeArg::Star, TypeArg::Star]);
    let shape = captures.applied("Shape", [TypeArg::Star, TypeArg::Covariant(para)]);
    assert_eq!(upward_projection(db, view, captures.s), shape);
    assert_eq!(
        upward_projection(
            db,
            view,
            captures.applied("Box", [TypeArg::Invariant(captures.s)])
        ),
        captures.applied("Box", [TypeArg::Covariant(shape)])
    );
}

#[test]
fn projecting_an_invocations_captures_keeps_an_expressions_whole_group() {
    let (db, file) = mutual_db();
    let db = db.db();
    let kept = MutualCaptures::at(db, file, CaptureSite::Expression(0));
    let boxed = kept.applied("Box", [TypeArg::Invariant(kept.s)]);
    assert_eq!(project_invocation_captures(db, kept.view, boxed), boxed);
    let local = MutualCaptures::at(db, file, CaptureSite::Receiver);
    let show = kept.applied(
        "Show",
        [TypeArg::Invariant(kept.s), TypeArg::Invariant(local.p)],
    );
    let shape = kept.applied("Shape", [TypeArg::Star, TypeArg::Star]);
    let para = kept.applied("Para", [TypeArg::Covariant(shape), TypeArg::Star]);
    assert_eq!(
        project_invocation_captures(db, kept.view, show),
        kept.applied(
            "Show",
            [TypeArg::Invariant(kept.s), TypeArg::Covariant(para)]
        )
    );
}

#[test]
fn inner_generic_methods_resolve_function_types_and_nested_type_params() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Pair<A, B>(val first: A, val second: B)\n\
         fun hostFn() {\n\
             val obj = object {\n\
                 fun <T> applyFn(f: (T) -> Unit) {\n\
                     val g: (T) -> Unit = f\n\
                 }\n\
             }\n\
         }\n\
         fun <T> outer(t: T) {\n\
             val o = object {\n\
                 fun <U> inner(u: U) {\n\
                     val p: Pair<T, U> = Pair(t, u)\n\
                 }\n\
             }\n\
         }\n\
         fun nestedInner() {\n\
             val o1 = object {\n\
                 fun <T> mid(t: T) {\n\
                     val o2 = object {\n\
                         fun <U> inner(u: U) {\n\
                             val p: Pair<T, U> = Pair(t, u)\n\
                         }\n\
                     }\n\
                 }\n\
             }\n\
         }",
    );
    db.seal_workspace();
    let db_ref = db.db();
    let file_id = sf.file_id(db_ref);

    // 1. Generic method in anonymous class with `(T) -> Unit`
    let host_fn = FunctionLoc::of_member(
        db_ref,
        file_id,
        vlie_declaration_types::ItemLoc::top_level(1),
        0,
    );
    let apply_fn = host_fn.child(
        db_ref,
        InnerStep {
            class: InnerClass::Anonymous(0),
            member: InnerMember::Method(0),
        },
    );
    let apply_body = vlie_hir_queries::function_body(db_ref, apply_fn);
    let apply_res = crate::infer_compat::inference(db_ref, apply_fn);
    assert!(
        apply_res.diagnostics.is_empty(),
        "expected clean inference for (T) -> Unit in inner generic method, got {:?}",
        apply_res.diagnostics
    );
    let g_binding = apply_body
        .body
        .bindings
        .iter()
        .find_map(|(id, b)| (b.name.as_str() == "g").then_some(id))
        .expect("binding g");
    let g_ty = *apply_res
        .binding_types
        .get(g_binding)
        .expect("binding g has type");
    assert!(
        !crate::infer_compat::walk::entry::has_unprintable_type(db_ref, g_ty),
        "g must resolve without Error, got {g_ty:?}"
    );
    assert!(
        matches!(
            g_ty.kind(db_ref),
            TypeKind::Function { params, .. }
                if params.len() == 1 && matches!(params[0].kind(db_ref), TypeKind::TypeParam { .. })
        ),
        "expected (T) -> Unit function type with TypeParam, got {g_ty:?}"
    );

    // 2. Outer top-level generic function + inner generic method (`Pair<T, U>`)
    let outer_fn = FunctionLoc::of_member(
        db_ref,
        file_id,
        vlie_declaration_types::ItemLoc::top_level(2),
        0,
    );
    let inner_fn = outer_fn.child(
        db_ref,
        InnerStep {
            class: InnerClass::Anonymous(0),
            member: InnerMember::Method(0),
        },
    );
    let inner_body = vlie_hir_queries::function_body(db_ref, inner_fn);
    let inner_res = crate::infer_compat::inference(db_ref, inner_fn);
    assert!(
        inner_res.diagnostics.is_empty(),
        "expected clean inference for Pair<T, U> in outer/inner generic methods, got {:?}",
        inner_res.diagnostics
    );
    let p_binding = inner_body
        .body
        .bindings
        .iter()
        .find_map(|(id, b)| (b.name.as_str() == "p").then_some(id))
        .expect("binding p");
    let p_ty = *inner_res
        .binding_types
        .get(p_binding)
        .expect("binding p has type");
    assert!(
        !crate::infer_compat::walk::entry::has_unprintable_type(db_ref, p_ty),
        "p must resolve without Error, got {p_ty:?}"
    );
    let TypeKind::Applied { args, .. } = p_ty.kind(db_ref) else {
        panic!("expected Applied Pair<T, U>, got {p_ty:?}");
    };
    assert_eq!(args.len(), 2);
    let (Some(t_arg), Some(u_arg)) = (args[0].inner(), args[1].inner()) else {
        panic!("expected invariant type arguments, got {args:?}");
    };
    let (TypeKind::TypeParam { owner: t_owner, .. }, TypeKind::TypeParam { owner: u_owner, .. }) =
        (t_arg.kind(db_ref), u_arg.kind(db_ref))
    else {
        panic!("expected TypeParam args for T and U, got ({t_arg:?}, {u_arg:?})");
    };
    assert_ne!(t_owner, u_owner, "T and U must belong to distinct owners");

    // 3. Nested inner generic methods (`mid<T>` -> `inner<U>` -> `Pair<T, U>`)
    let nested_fn = FunctionLoc::of_member(
        db_ref,
        file_id,
        vlie_declaration_types::ItemLoc::top_level(3),
        0,
    );
    let mid_fn = nested_fn.child(
        db_ref,
        InnerStep {
            class: InnerClass::Anonymous(0),
            member: InnerMember::Method(0),
        },
    );
    let deep_inner_fn = mid_fn.child(
        db_ref,
        InnerStep {
            class: InnerClass::Anonymous(0),
            member: InnerMember::Method(0),
        },
    );
    let deep_body = vlie_hir_queries::function_body(db_ref, deep_inner_fn);
    let deep_res = crate::infer_compat::inference(db_ref, deep_inner_fn);
    assert!(
        deep_res.diagnostics.is_empty(),
        "expected clean inference for Pair<T, U> in nested inner generic methods, got {:?}",
        deep_res.diagnostics
    );
    let deep_p_binding = deep_body
        .body
        .bindings
        .iter()
        .find_map(|(id, b)| (b.name.as_str() == "p").then_some(id))
        .expect("deep binding p");
    let deep_p_ty = *deep_res
        .binding_types
        .get(deep_p_binding)
        .expect("deep binding p has type");
    assert!(
        !crate::infer_compat::walk::entry::has_unprintable_type(db_ref, deep_p_ty),
        "deep p must resolve without Error, got {deep_p_ty:?}"
    );
    let TypeKind::Applied { args, .. } = deep_p_ty.kind(db_ref) else {
        panic!("expected Applied Pair<T, U>, got {deep_p_ty:?}");
    };
    assert_eq!(args.len(), 2);
    let (Some(t_arg), Some(u_arg)) = (args[0].inner(), args[1].inner()) else {
        panic!("expected invariant type arguments, got {args:?}");
    };
    let (TypeKind::TypeParam { owner: t_owner, .. }, TypeKind::TypeParam { owner: u_owner, .. }) =
        (t_arg.kind(db_ref), u_arg.kind(db_ref))
    else {
        panic!("expected TypeParam args for T and U, got ({t_arg:?}, {u_arg:?})");
    };
    assert_ne!(t_owner, u_owner, "T and U must belong to distinct owners");
}

#[test]
fn project_invocation_captures_handles_deep_nesting_and_dag_without_blowup() {
    let (db, file) = mutual_db();
    let db = db.db();
    let captures = MutualCaptures::at(db, file, CaptureSite::Receiver);
    let view = captures.view;

    // 45-level binary DAG would visit 2^45 paths without memoization.
    let mut dag = captures.s;
    for _ in 0..45 {
        dag = captures.applied("Show", [TypeArg::Invariant(dag), TypeArg::Invariant(dag)]);
    }
    let projected_dag = project_invocation_captures(db, view, dag);
    assert!(
        !projected_dag.has_transient_capture(db),
        "projected DAG must eliminate transient captures"
    );

    // Deep linear nesting beyond MAX_DEPTH must not overflow the stack.
    let mut deep = captures.s;
    for _ in 0..256 {
        deep = captures.applied("Box", [TypeArg::Invariant(deep)]);
    }
    let _ = project_invocation_captures(db, view, deep);
}
