// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for value_based_where_identity_expected and is_value_based_class.

use super::*;

#[test]
fn value_based_where_identity_expected_covers_wildcards_outer_bounds_captures_and_intersections() {
    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public class Object {} public interface Runnable {}");
    let (_, file) = fixture.add_java(
        "package p;
         @jdk.internal.ValueBased final class Val1 {}
         @jdk.internal.ValueBased final class Val2 {}
         class Plain {}
         class PlainBox<X> {}
         class Holder<@jdk.internal.RequiresIdentity T> {
             class Inner<U> {}
         }
         class Pair<@jdk.internal.RequiresIdentity A, @jdk.internal.RequiresIdentity B> {}
         class SecondOnly<A, @jdk.internal.RequiresIdentity B> {}
         class BoundedVars<
             SingleHolder extends Holder<Val1>,
             ValBounded extends Val1,
             MultiJava extends Holder<Val1> & Runnable,
             Unbounded,
             CycA extends CycB,
             CycB extends CycA
         > {}",
    );
    let (_, kt_file) = fixture.add_kotlin(
        "package p
         class MultiKt<U> where U : Holder<Val1>, U : Runnable",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, file);
    let kt_view = ClassViewKey::of_file(db, kt_file);

    let obj_id = resolve_type_id_in_view(db, view, "java.lang", "Object").expect("Object");
    let run_id = resolve_type_id_in_view(db, view, "java.lang", "Runnable").expect("Runnable");
    let val1_id = resolve_type_id_in_view(db, view, "p", "Val1").expect("Val1");
    let val2_id = resolve_type_id_in_view(db, view, "p", "Val2").expect("Val2");
    let plain_id = resolve_type_id_in_view(db, view, "p", "Plain").expect("Plain");
    let plain_box_id = resolve_type_id_in_view(db, view, "p", "PlainBox").expect("PlainBox");
    let holder_id = resolve_type_id_in_view(db, view, "p", "Holder").expect("Holder");
    let inner_id = TypeId::new(
        db,
        DeclOrigin::Source(file),
        FqName::from_segments("p", &["Holder", "Inner"]),
    );
    let pair_id = resolve_type_id_in_view(db, view, "p", "Pair").expect("Pair");
    let second_id = resolve_type_id_in_view(db, view, "p", "SecondOnly").expect("SecondOnly");
    let bounded_id = resolve_type_id_in_view(db, view, "p", "BoundedVars").expect("BoundedVars");
    let multi_kt_id = resolve_type_id_in_view(db, kt_view, "p", "MultiKt").expect("MultiKt");

    let obj_ty = applied(db, obj_id);
    let run_ty = applied(db, run_id);
    let val1_ty = applied(db, val1_id);
    let val2_ty = applied(db, val2_id);
    let plain_ty = applied(db, plain_id);
    let holder_val1 = applied_args(db, holder_id, [TypeArg::Invariant(val1_ty)]);
    let holder_plain = applied_args(db, holder_id, [TypeArg::Invariant(plain_ty)]);

    // Non-requiring PlainBox<Val1> does not match.
    assert_eq!(
        value_based_where_identity_expected(
            db,
            view,
            applied_args(db, plain_box_id, [TypeArg::Invariant(val1_ty)])
        ),
        None
    );

    // Multi-parameter: matches second param, and when both match returns the first.
    assert_eq!(
        value_based_where_identity_expected(
            db,
            view,
            applied_args(
                db,
                second_id,
                [TypeArg::Invariant(val1_ty), TypeArg::Invariant(val2_ty)]
            )
        ),
        Some(val2_ty)
    );
    assert_eq!(
        value_based_where_identity_expected(
            db,
            view,
            applied_args(
                db,
                pair_id,
                [TypeArg::Invariant(val1_ty), TypeArg::Invariant(val2_ty)]
            )
        ),
        Some(val1_ty)
    );

    // Wildcards (Covariant, Contravariant, Star) do NOT directly match Holder's T.
    for wildcard in [
        TypeArg::Covariant(val1_ty),
        TypeArg::Contravariant(val1_ty),
        TypeArg::Star,
    ] {
        assert_eq!(
            value_based_where_identity_expected(db, view, applied_args(db, holder_id, [wildcard])),
            None,
            "wildcard argument should not directly trigger identity warning"
        );
    }

    // Wildcards DO recurse into their inner type: PlainBox<? extends Holder<Val1>> and ? super.
    assert_eq!(
        value_based_where_identity_expected(
            db,
            view,
            applied_args(db, plain_box_id, [TypeArg::Covariant(holder_val1)])
        ),
        Some(val1_ty)
    );
    assert_eq!(
        value_based_where_identity_expected(
            db,
            view,
            applied_args(db, plain_box_id, [TypeArg::Contravariant(holder_val1)])
        ),
        Some(val1_ty)
    );

    // Outer enclosing type argument: Holder<Val1>.Inner<Plain> matches Val1, Holder<Plain>.Inner<Plain> does not.
    let inner_with_val_outer = Type::new(
        db,
        TypeKind::Applied {
            base: inner_id,
            args: Box::new([TypeArg::Invariant(plain_ty)]),
            outer: Some(holder_val1),
        },
        Nullability::NotNull,
    );
    assert_eq!(
        value_based_where_identity_expected(db, view, inner_with_val_outer),
        Some(val1_ty)
    );
    let inner_with_plain_outer = Type::new(
        db,
        TypeKind::Applied {
            base: inner_id,
            args: Box::new([TypeArg::Invariant(plain_ty)]),
            outer: Some(holder_plain),
        },
        Nullability::NotNull,
    );
    assert_eq!(
        value_based_where_identity_expected(db, view, inner_with_plain_outer),
        None
    );

    // Single-bound type parameter `SingleHolder extends Holder<Val1>` follows its bound.
    let single_holder_tp = Type::new(
        db,
        TypeKind::TypeParam {
            owner: bounded_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    assert_eq!(
        value_based_where_identity_expected(db, view, single_holder_tp),
        Some(val1_ty.with_top_nullability(db, Nullability::Unknown))
    );

    // A type variable bounded by a value-based class does NOT count when passed to Holder<ValBounded>.
    let val_bounded_tp = Type::new(
        db,
        TypeKind::TypeParam {
            owner: bounded_id,
            index: 1,
        },
        Nullability::NotNull,
    );
    assert_eq!(
        value_based_where_identity_expected(
            db,
            view,
            applied_args(db, holder_id, [TypeArg::Invariant(val_bounded_tp)])
        ),
        None
    );

    // Multi-bound type param in Java (intersection bound) and Kotlin (2-element where clause) are skipped.
    let multi_java_tp = Type::new(
        db,
        TypeKind::TypeParam {
            owner: bounded_id,
            index: 2,
        },
        Nullability::NotNull,
    );
    assert_eq!(
        value_based_where_identity_expected(db, view, multi_java_tp),
        None
    );
    let multi_kt_tp = Type::new(
        db,
        TypeKind::TypeParam {
            owner: multi_kt_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    assert_eq!(
        value_based_where_identity_expected(db, kt_view, multi_kt_tp),
        None
    );

    // Unbounded type param -> None.
    let unbounded_tp = Type::new(
        db,
        TypeKind::TypeParam {
            owner: bounded_id,
            index: 3,
        },
        Nullability::NotNull,
    );
    assert_eq!(
        value_based_where_identity_expected(db, view, unbounded_tp),
        None
    );

    // Cyclic type parameters `<CycA extends CycB, CycB extends CycA>` terminate via seen dedup.
    let cyc_a = Type::new(
        db,
        TypeKind::TypeParam {
            owner: bounded_id,
            index: 4,
        },
        Nullability::NotNull,
    );
    assert_eq!(value_based_where_identity_expected(db, view, cyc_a), None);

    // Captured type variable checks both upper and lower bounds.
    let cap_upper = Type::new(
        db,
        TypeKind::Captured {
            owner: plain_box_id,
            index: 0,
            upper: holder_val1,
            lower: None,
            site: CaptureSite::Expression(0),
            siblings: Box::new([]),
        },
        Nullability::NotNull,
    );
    assert_eq!(
        value_based_where_identity_expected(db, view, cap_upper),
        Some(val1_ty)
    );

    let cap_lower = Type::new(
        db,
        TypeKind::Captured {
            owner: plain_box_id,
            index: 0,
            upper: obj_ty,
            lower: Some(holder_val1),
            site: CaptureSite::Expression(1),
            siblings: Box::new([]),
        },
        Nullability::NotNull,
    );
    assert_eq!(
        value_based_where_identity_expected(db, view, cap_lower),
        Some(val1_ty)
    );

    // Self-referential F-bounded capture terminates via seen dedup.
    let self_placeholder = Type::capture_self_placeholder(db, plain_box_id, 0);
    let self_upper = applied_args(db, plain_box_id, [TypeArg::Invariant(self_placeholder)]);
    let self_caps = Type::capture_group(
        db,
        plain_box_id,
        CaptureSite::Expression(2),
        &[CaptureBounds {
            index: 0,
            upper: self_upper,
            lower: None,
        }],
        Nullability::NotNull,
    );
    assert_eq!(
        value_based_where_identity_expected(db, view, self_caps[0]),
        None
    );

    // Direct intersection type is never read per JEP 390.
    let inter = Type::new(
        db,
        TypeKind::Intersection(Box::new([holder_val1, run_ty])),
        Nullability::NotNull,
    );
    assert_eq!(value_based_where_identity_expected(db, view, inter), None);

    // Leaf non-class types return None.
    for leaf in [
        Type::new_primitive(db, PrimitiveType::Int),
        Type::new_unit(db),
        Type::new_error(db),
        Type::null_type(db),
    ] {
        assert_eq!(value_based_where_identity_expected(db, view, leaf), None);
    }
}

#[test]
fn is_value_based_class_distinguishes_applied_from_all_other_type_kinds() {
    let mut fixture = TestDb::new();
    let (_, file) = fixture.add_java(
        "package p;
         @jdk.internal.ValueBased final class Val<X> {}
         class Plain {}
         interface Iface {}
         class VarOwner<T extends Val<Plain>> {}",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, file);

    let val_id = resolve_type_id_in_view(db, view, "p", "Val").expect("Val");
    let plain_id = resolve_type_id_in_view(db, view, "p", "Plain").expect("Plain");
    let iface_id = resolve_type_id_in_view(db, view, "p", "Iface").expect("Iface");
    let var_owner = resolve_type_id_in_view(db, view, "p", "VarOwner").expect("VarOwner");

    let val_not_null = applied_args(db, val_id, [TypeArg::Invariant(applied(db, plain_id))]);
    let val_nullable = Type::new(db, val_not_null.kind(db).clone(), Nullability::Nullable);
    let val_unknown = Type::new(db, val_not_null.kind(db).clone(), Nullability::Unknown);
    assert!(is_value_based_class(db, view, val_not_null));
    assert!(is_value_based_class(db, view, val_nullable));
    assert!(is_value_based_class(db, view, val_unknown));
    assert!(!is_value_based_class(db, view, applied(db, plain_id)));

    // Arrays, primitives, type params, captures, intersections, unit, never, error -> all false.
    let val_tp = Type::new(
        db,
        TypeKind::TypeParam {
            owner: var_owner,
            index: 0,
        },
        Nullability::NotNull,
    );
    let val_cap = Type::new(
        db,
        TypeKind::Captured {
            owner: var_owner,
            index: 0,
            upper: val_not_null,
            lower: None,
            site: CaptureSite::Expression(0),
            siblings: Box::new([]),
        },
        Nullability::NotNull,
    );
    let val_inter = Type::new(
        db,
        TypeKind::Intersection(Box::new([val_not_null, applied(db, iface_id)])),
        Nullability::NotNull,
    );
    for non_class in [
        Type::new(db, TypeKind::Array(val_not_null), Nullability::NotNull),
        Type::new_primitive(db, PrimitiveType::Long),
        Type::new_unit(db),
        Type::new_error(db),
        Type::null_type(db),
        val_tp,
        val_cap,
        val_inter,
    ] {
        assert!(
            !is_value_based_class(db, view, non_class),
            "expected false for {:?}",
            non_class.kind(db)
        );
    }
}
