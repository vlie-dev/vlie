// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for leftmost_declared_bound, upper bounds, erroneous bounds, and cycle detection.

use super::*;

#[test]
fn leftmost_declared_bound_handles_single_type_var_intersection_unbounded_and_unreadable() {
    let mut fixture = TestDb::new();
    let (_, file) = fixture.add_java(
        "package p;
         interface Cloneable {}
         interface Comparable<X> {}
         class C<T, U extends T, V extends Comparable<V> & Cloneable, W extends Cloneable> {}",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, file);
    let c_id = resolve_type_id_in_view(db, view, "p", "C").expect("C");
    let comparable_id = resolve_type_id_in_view(db, view, "p", "Comparable").expect("Comparable");
    let cloneable_id = resolve_type_id_in_view(db, view, "p", "Cloneable").expect("Cloneable");

    // Unbounded T -> None.
    assert!(leftmost_declared_bound(db, view, c_id, 0).is_none());

    // Type variable bound U extends T -> Some(TypeParam(T)).
    let u_left = leftmost_declared_bound(db, view, c_id, 1).expect("U leftmost");
    assert!(matches!(
        u_left.kind(db),
        TypeKind::TypeParam { owner, index: 0 } if *owner == c_id
    ));

    // Intersection bound V extends Comparable<V> & Cloneable -> Some(Comparable<V>).
    let v_left = leftmost_declared_bound(db, view, c_id, 2).expect("V leftmost");
    let TypeKind::Applied { base, args, .. } = v_left.kind(db) else {
        panic!("expected Comparable<V>, got {:?}", v_left.kind(db));
    };
    assert_eq!(*base, comparable_id);
    assert!(matches!(
        args[0].inner().expect("V arg").kind(db),
        TypeKind::TypeParam { owner, index: 2 } if *owner == c_id
    ));

    // Single class/interface bound W extends Cloneable -> Some(Cloneable).
    let w_left = leftmost_declared_bound(db, view, c_id, 3).expect("W leftmost");
    assert!(matches!(w_left.kind(db), TypeKind::Applied { base, .. } if *base == cloneable_id));

    // Out of bounds index -> None.
    assert!(leftmost_declared_bound(db, view, c_id, 4).is_none());
}

#[test]
fn type_parameter_upper_bounds_returns_written_bounds_and_falls_back_for_kotlin_builtin() {
    let mut fixture = TestDb::new();
    let (_, file) = fixture.add_java(
        "package p;
         interface Box<X> {}
         class C<T, U extends Box<T>, V extends T> {}",
    );
    let (_, kt_file) = fixture.add_kotlin("package p; fun use() {}");
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, file);
    let kt_view = ClassViewKey::of_file(db, kt_file);
    let c_id = resolve_type_id_in_view(db, view, "p", "C").expect("C");
    let box_id = resolve_type_id_in_view(db, view, "p", "Box").expect("Box");

    // Source bounds keep type arguments and type-variable bounds.
    assert!(type_parameter_upper_bounds(db, view, c_id, 0).is_empty());
    let u_bounds = type_parameter_upper_bounds(db, view, c_id, 1);
    assert_eq!(u_bounds.len(), 1);
    assert!(matches!(
        u_bounds[0].kind(db),
        TypeKind::Applied { base, args, .. } if *base == box_id && args.len() == 1
    ));
    let v_bounds = type_parameter_upper_bounds(db, view, c_id, 2);
    assert_eq!(v_bounds.len(), 1);
    assert!(matches!(
        v_bounds[0].kind(db),
        TypeKind::TypeParam { owner, index: 0 } if *owner == c_id
    ));

    // Kotlin builtin `kotlin.Enum` has DeclOrigin::Error so declared_bounds_as_written
    // returns None, exercising the type_param_bound_classes fallback in type_parameter_upper_bounds.
    let kt_enum = kotlin_builtin_type_id_in_view(db, kt_view, "Enum").expect("kotlin.Enum");
    assert!(declared_bounds_as_written(db, kt_view, kt_enum, 0).is_none());
    let fallback_bounds = type_parameter_upper_bounds(db, kt_view, kt_enum, 0);
    assert_eq!(fallback_bounds.len(), 1);
    assert!(matches!(
        fallback_bounds[0].kind(db),
        TypeKind::Applied { base, args, outer: None } if *base == kt_enum && args.is_empty()
    ));
}

#[test]
fn bound_is_erroneous_covers_type_param_first_local_class_additional_and_all_kind_combinations() {
    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public interface Runnable { void run(); }");
    let (_, file) = fixture.add_java(
        "package p;
         interface I1 {}
         interface I2 {}
         class Base1 {}
         class Base2 {}
         enum MyEnum { A }
         record MyRecord(int x) {}
         class Cases<
             T,
             P1 extends T & Runnable,
             SingleCls extends Base1,
             SingleVar extends T,
             ClsAndIface extends Base1 & I1,
             ClsAndTwoIfaces extends Base1 & I1 & I2,
             IfaceAndIface extends I1 & I2,
             ClsAndCls extends Base1 & Base2,
             IfaceAndCls extends I1 & Base1,
             IfaceAndEnum extends I1 & MyEnum,
             IfaceAndRec extends I1 & MyRecord
         > {
             void localTests() {
                 class LocalClass {}
                 interface LocalIface {}
                 enum LocalEnum { X }
                 record LocalRecord(int v) {}
                 class LocalBounds<
                     BadCls extends Runnable & LocalClass,
                     GoodIface extends Runnable & LocalIface,
                     BadEnum extends Runnable & LocalEnum,
                     BadRec extends Runnable & LocalRecord
                 > {}
             }
         }",
    );
    let (_, kt_file) = fixture.add_kotlin(
        "package p
         open class KBase1
         open class KBase2
         class KCases<T> where T : KBase1, T : KBase2",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, file);
    let kt_view = ClassViewKey::of_file(db, kt_file);

    let cases = resolve_type_id_in_view(db, view, "p", "Cases").expect("Cases");
    let base1 = resolve_type_id_in_view(db, view, "p", "Base1").expect("Base1");
    let base2 = resolve_type_id_in_view(db, view, "p", "Base2").expect("Base2");
    let i1 = resolve_type_id_in_view(db, view, "p", "I1").expect("I1");

    // Empty bounds -> false.
    assert!(!bound_is_erroneous(db, view, cases, &[]));

    // Regression: <P1 extends T & Runnable> where first bound is a type param with additional bound.
    let p1 = declared_bounds_as_written(db, view, cases, 1).expect("P1");
    assert!(
        bound_is_erroneous(db, view, cases, &p1),
        "JLS 4.4 forbids additional bounds after a type variable: {:?}",
        p1
    );

    // Single class bound & single type param bound -> false.
    let single_cls = declared_bounds_as_written(db, view, cases, 2).expect("SingleCls");
    assert!(!bound_is_erroneous(db, view, cases, &single_cls));
    let single_var = declared_bounds_as_written(db, view, cases, 3).expect("SingleVar");
    assert!(!bound_is_erroneous(db, view, cases, &single_var));

    // Valid Java intersections: class + interface, class + 2 interfaces, interface + interface -> false.
    let cls_iface = declared_bounds_as_written(db, view, cases, 4).expect("ClsAndIface");
    assert!(!bound_is_erroneous(db, view, cases, &cls_iface));
    let cls_two_ifaces = declared_bounds_as_written(db, view, cases, 5).expect("ClsAndTwoIfaces");
    assert!(!bound_is_erroneous(db, view, cases, &cls_two_ifaces));
    let iface_iface = declared_bounds_as_written(db, view, cases, 6).expect("IfaceAndIface");
    assert!(!bound_is_erroneous(db, view, cases, &iface_iface));

    // Invalid Java intersections: class+class, interface+class, interface+enum, interface+record -> true.
    for (idx, label) in [
        (7, "ClsAndCls"),
        (8, "IfaceAndCls"),
        (9, "IfaceAndEnum"),
        (10, "IfaceAndRec"),
    ] {
        let bounds = declared_bounds_as_written(db, view, cases, idx).expect(label);
        assert!(
            bound_is_erroneous(db, view, cases, &bounds),
            "expected {label} to be erroneous"
        );
    }

    // Separate bounds slice (not wrapped in Intersection) also checks all parts.
    assert!(bound_is_erroneous(
        db,
        view,
        cases,
        &[applied(db, base1), applied(db, base2)]
    ));
    assert!(!bound_is_erroneous(
        db,
        view,
        cases,
        &[applied(db, base1), applied(db, i1)]
    ));

    // Regression: local class / enum / record as additional bound vs local interface.
    let local_fn = FunctionLoc::of_member(db, file, ItemLoc::top_level(6), 0);
    let bwsm = function_body(db, local_fn);
    let local_cls = local_class_type_id(db, &bwsm.body, local_fn, 0).expect("LocalClass");
    let local_iface = local_class_type_id(db, &bwsm.body, local_fn, 1).expect("LocalIface");
    let local_enum = local_class_type_id(db, &bwsm.body, local_fn, 2).expect("LocalEnum");
    let local_rec = local_class_type_id(db, &bwsm.body, local_fn, 3).expect("LocalRecord");
    let local_bounds = local_class_type_id(db, &bwsm.body, local_fn, 4).expect("LocalBounds");
    let runnable = resolve_type_id_in_view(db, view, "java.lang", "Runnable").expect("Runnable");

    let run_ty = applied(db, runnable);
    assert!(bound_is_erroneous(
        db,
        view,
        local_bounds,
        &[run_ty, applied(db, local_cls)]
    ));
    assert!(!bound_is_erroneous(
        db,
        view,
        local_bounds,
        &[run_ty, applied(db, local_iface)]
    ));
    assert!(bound_is_erroneous(
        db,
        view,
        local_bounds,
        &[run_ty, applied(db, local_enum)]
    ));
    assert!(bound_is_erroneous(
        db,
        view,
        local_bounds,
        &[run_ty, applied(db, local_rec)]
    ));

    // Kotlin owner always returns false even with multiple class bounds.
    let k_cases = resolve_type_id_in_view(db, kt_view, "p", "KCases").expect("KCases");
    let k_bounds = declared_bounds_as_written(db, kt_view, k_cases, 0).expect("K bounds");
    assert_eq!(k_bounds.len(), 2);
    assert!(!bound_is_erroneous(db, kt_view, k_cases, &k_bounds));

    // Non-source (Error) owner always returns false.
    let err_owner = TypeId::new(db, DeclOrigin::Error, FqName::from_segments("p", &["Err"]));
    assert!(!bound_is_erroneous(
        db,
        view,
        err_owner,
        &[applied(db, base1), applied(db, base2)]
    ));
}

#[test]
fn bound_is_cyclic_covers_self_two_three_multi_diamond_tail_inner_and_kotlin() {
    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public interface Runnable { void run(); }");
    let (_, java_file) = fixture.add_java(
        "package p;
         class SelfCycle<A extends A> {}
         class ThreeCycle<A extends B, B extends C, C extends A> {}
         class MultiBoundCycle<A extends B & C, B extends Runnable, C extends A> {}
         class NonCyclicDiamond<A extends B & C, B extends D, C extends D, D extends Runnable> {}
         class TailIntoCycle<X extends A, A extends B, B extends A> {}
         class MethodAndLocalCycles {
             <A extends B, B extends A> void m() {
                 class LocalCycle<P extends Q, Q extends P> {
                     <R extends S, S extends R> void inner() {}
                 }
             }
         }",
    );
    let (_, kt_file) = fixture.add_kotlin("package p; class KotlinCycle<A : B, B : A>");
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, java_file);
    let kt_view = ClassViewKey::of_file(db, kt_file);

    // Direct self-cycle.
    let self_cycle = resolve_type_id_in_view(db, view, "p", "SelfCycle").expect("SelfCycle");
    assert!(bound_is_cyclic(db, view, self_cycle, 0));

    // 3-cycle: all three participate.
    let three = resolve_type_id_in_view(db, view, "p", "ThreeCycle").expect("ThreeCycle");
    assert!(bound_is_cyclic(db, view, three, 0));
    assert!(bound_is_cyclic(db, view, three, 1));
    assert!(bound_is_cyclic(db, view, three, 2));

    // Multi-bound cycle: A -> {B, C}, B -> Runnable, C -> A.
    let multi = resolve_type_id_in_view(db, view, "p", "MultiBoundCycle").expect("MultiBoundCycle");
    assert!(bound_is_cyclic(db, view, multi, 0));
    assert!(!bound_is_cyclic(db, view, multi, 1));
    assert!(bound_is_cyclic(db, view, multi, 2));

    // Non-cyclic diamond: none are cyclic.
    let diamond =
        resolve_type_id_in_view(db, view, "p", "NonCyclicDiamond").expect("NonCyclicDiamond");
    for idx in 0..4 {
        assert!(!bound_is_cyclic(db, view, diamond, idx));
    }

    // Tail into a cycle: X leads into A <-> B without reaching X again.
    let tail = resolve_type_id_in_view(db, view, "p", "TailIntoCycle").expect("TailIntoCycle");
    assert!(!bound_is_cyclic(db, view, tail, 0));
    assert!(bound_is_cyclic(db, view, tail, 1));
    assert!(bound_is_cyclic(db, view, tail, 2));

    // Method, local class, and inner method cycles.
    let m_fn = FunctionLoc::of_member(db, java_file, ItemLoc::top_level(5), 0);
    let (_, m_owner) = function_type_params(db, m_fn).expect("m type params");
    assert!(bound_is_cyclic(db, view, m_owner, 0));
    assert!(bound_is_cyclic(db, view, m_owner, 1));

    let bwsm = function_body(db, m_fn);
    let local_cycle = local_class_type_id(db, &bwsm.body, m_fn, 0).expect("LocalCycle");
    assert!(bound_is_cyclic(db, view, local_cycle, 0));
    assert!(bound_is_cyclic(db, view, local_cycle, 1));

    let inner_fn = m_fn.child(
        db,
        InnerStep {
            class: InnerClass::Local(0),
            member: InnerMember::Method(0),
        },
    );
    let (_, inner_owner) = function_type_params(db, inner_fn).expect("inner type params");
    assert!(bound_is_cyclic(db, view, inner_owner, 0));
    assert!(bound_is_cyclic(db, view, inner_owner, 1));

    // Kotlin source always returns false.
    let kt_cycle = resolve_type_id_in_view(db, kt_view, "p", "KotlinCycle").expect("KotlinCycle");
    assert!(!bound_is_cyclic(db, kt_view, kt_cycle, 0));
    assert!(!bound_is_cyclic(db, kt_view, kt_cycle, 1));
}
