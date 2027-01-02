// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated unit tests for `vlie_inference_candidate_mapping::extension_property_receiver_fit`.

use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_candidate_mapping::extension_property_receiver_fit::{
    takes_receiver, taking_receiver,
};
use vlie_inference_candidate_mapping::property_invoke_candidates::competing_extension_property;
use vlie_salsa::TestDb;
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

use crate::common::{
    StubWalk, add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, context_for, find_expr,
    resolve_class,
};

fn path_expr<'db>(
    ctx: &vlie_inference_context::context::InferenceContext<'db>,
    name: &str,
) -> ExprId<'db> {
    find_expr(
        ctx,
        |e| matches!(e, Expr::Path(p) if p.segments.len() == 1 && p.segments[0].as_str() == name),
    )
}

#[test]
fn takes_receiver_matches_instance_member_only_when_non_null() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         class Item {\n\
             val title: String = \"\"\n\
         }\n\
         fun caller() {\n\
             val x = marker\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 1, 0);
    let expr = path_expr(&ctx, "marker");
    let item_tid = resolve_class(db.db(), "demo", "Item");
    let non_null = applied_ty(db.db(), item_tid, &[], Nullability::NotNull);
    let nullable = applied_ty(db.db(), item_tid, &[], Nullability::Nullable);
    let unknown = applied_ty(db.db(), item_tid, &[], Nullability::Unknown);

    assert!(takes_receiver::<StubWalk>(&ctx, expr, "title", non_null));
    assert!(!takes_receiver::<StubWalk>(&ctx, expr, "title", nullable));
    assert!(!takes_receiver::<StubWalk>(&ctx, expr, "title", unknown));
    assert!(!takes_receiver::<StubWalk>(&ctx, expr, "missing", non_null));
}

#[test]
fn takes_receiver_ignores_java_static_fields_under_instance_scope() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    db.add_java(
        "package demo;\n\
         public class JHolder {\n\
             public static int STATIC_COUNT = 1;\n\
             public int instanceCount = 2;\n\
         }\n",
    );
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         fun caller() {\n\
             val x = marker\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 0, 0);
    let expr = path_expr(&ctx, "marker");
    let jholder_tid = resolve_class(db.db(), "demo", "JHolder");
    let jholder_ty = applied_ty(db.db(), jholder_tid, &[], Nullability::NotNull);

    assert!(takes_receiver::<StubWalk>(
        &ctx,
        expr,
        "instanceCount",
        jholder_ty
    ));
    assert!(!takes_receiver::<StubWalk>(
        &ctx,
        expr,
        "STATIC_COUNT",
        jholder_ty
    ));
}

#[test]
fn takes_receiver_matches_extension_properties_with_exact_nullability_and_subtyping() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         open class Base\n\
         class Sub : Base()\n\
         val Base.nonNullExt: Int get() = 1\n\
         val Base?.nullableExt: String get() = \"\"\n\
         fun caller() {\n\
             val x = marker\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 4, 0);
    let expr = path_expr(&ctx, "marker");
    let base_tid = resolve_class(db.db(), "demo", "Base");
    let sub_tid = resolve_class(db.db(), "demo", "Sub");
    let base_nn = applied_ty(db.db(), base_tid, &[], Nullability::NotNull);
    let base_null = applied_ty(db.db(), base_tid, &[], Nullability::Nullable);
    let sub_nn = applied_ty(db.db(), sub_tid, &[], Nullability::NotNull);
    let sub_null = applied_ty(db.db(), sub_tid, &[], Nullability::Nullable);

    // Non-null extension fits Base and Sub, but rejects nullable Base? and Sub?.
    assert!(takes_receiver::<StubWalk>(
        &ctx,
        expr,
        "nonNullExt",
        base_nn
    ));
    assert!(takes_receiver::<StubWalk>(&ctx, expr, "nonNullExt", sub_nn));
    assert!(!takes_receiver::<StubWalk>(
        &ctx,
        expr,
        "nonNullExt",
        base_null
    ));
    assert!(!takes_receiver::<StubWalk>(
        &ctx,
        expr,
        "nonNullExt",
        sub_null
    ));

    // Nullable extension fits both non-null and nullable Base/Sub.
    assert!(takes_receiver::<StubWalk>(
        &ctx,
        expr,
        "nullableExt",
        base_nn
    ));
    assert!(takes_receiver::<StubWalk>(
        &ctx,
        expr,
        "nullableExt",
        base_null
    ));
    assert!(takes_receiver::<StubWalk>(
        &ctx,
        expr,
        "nullableExt",
        sub_nn
    ));
    assert!(takes_receiver::<StubWalk>(
        &ctx,
        expr,
        "nullableExt",
        sub_null
    ));
}

#[test]
fn takes_receiver_searches_all_parts_of_intersection_receiver() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         interface Left { val leftProp: Int }\n\
         interface Right { val rightProp: String }\n\
         fun caller() {\n\
             val x = marker\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 2, 0);
    let expr = path_expr(&ctx, "marker");
    let left_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "Left"),
        &[],
        Nullability::NotNull,
    );
    let right_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "Right"),
        &[],
        Nullability::NotNull,
    );
    let both = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([left_ty, right_ty])),
        Nullability::NotNull,
    );

    assert!(takes_receiver::<StubWalk>(&ctx, expr, "leftProp", both));
    assert!(takes_receiver::<StubWalk>(&ctx, expr, "rightProp", both));
    assert!(!takes_receiver::<StubWalk>(&ctx, expr, "neither", both));
}

#[test]
fn taking_receiver_substitutes_generic_extension_property_type_and_honors_predicate() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         class Box<T>(val raw: T)\n\
         val <T> Box<T>.unwrapped: T get() = raw\n\
         fun caller() {\n\
             val x = marker\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 2, 0);
    let expr = path_expr(&ctx, "marker");
    let box_tid = resolve_class(db.db(), "demo", "Box");
    let str_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let int_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let box_str = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let box_str_null = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(str_ty)],
        Nullability::Nullable,
    );

    let prop = taking_receiver::<StubWalk>(&ctx, expr, "unwrapped", box_str, &|_| true)
        .expect("expected generic extension property");
    assert_eq!(prop.ty, str_ty);
    assert_eq!(prop.receiver, box_str);
    assert!(prop.dispatch.is_none());

    // Predicate rejecting `String` suppresses the match.
    let rejected =
        taking_receiver::<StubWalk>(&ctx, expr, "unwrapped", box_str, &|p| p.ty == int_ty);
    assert!(rejected.is_none());

    // Nullable receiver is rejected directly by `taking_receiver`.
    let on_null = taking_receiver::<StubWalk>(&ctx, expr, "unwrapped", box_str_null, &|_| true);
    assert!(on_null.is_none());
}

#[test]
fn taking_receiver_populates_dispatch_for_member_extension_and_falls_back_to_outer_scope_when_rejected()
 {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         class Target\n\
         val Target.tag: String get() = \"outer\"\n\
         class Host {\n\
             val Target.tag: Int get() = 1\n\
             fun run() {\n\
                 val x = marker\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 2, 1);
    let expr = path_expr(&ctx, "marker");
    let target_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "Target"),
        &[],
        Nullability::NotNull,
    );
    let host_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "Host"),
        &[],
        Nullability::NotNull,
    );
    let int_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );

    // Inner member extension wins when predicate accepts any type.
    let inner = taking_receiver::<StubWalk>(&ctx, expr, "tag", target_ty, &|_| true)
        .expect("expected member extension");
    assert_eq!(inner.ty, int_ty);
    assert_eq!(inner.dispatch, Some(host_ty));

    // Rejecting `Int` skips the inner member extension and selects the outer top-level `String`.
    let outer = taking_receiver::<StubWalk>(&ctx, expr, "tag", target_ty, &|p| p.ty == str_ty)
        .expect("expected outer top-level extension");
    assert_eq!(outer.ty, str_ty);
    assert!(outer.dispatch.is_none());
}

#[test]
fn on_receiver_matching_recovers_non_null_extension_for_nullable_receiver_without_competitors() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         class Target\n\
         val Target.action: () -> Unit get() = {}\n\
         fun caller(t: Target?) {\n\
             t.action()\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 2, 0);
    let call_expr = find_expr(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == "action"),
    );
    let target_null = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "Target"),
        &[],
        Nullability::Nullable,
    );

    // Direct `taking_receiver` rejects `Target?` because `action` is declared on non-null `Target`.
    assert!(
        taking_receiver::<StubWalk>(&ctx, call_expr, "action", target_null, &|_| true).is_none()
    );

    // `competing_extension_property` with no competitors delegates to `on_receiver_matching`,
    // which recovers through the non-null form of `Target?`.
    let recovered = competing_extension_property::<StubWalk>(
        &ctx,
        call_expr,
        "action",
        vec![target_null],
        &[],
        false,
        &|_, _| true,
    );
    assert!(recovered.is_some());
}
