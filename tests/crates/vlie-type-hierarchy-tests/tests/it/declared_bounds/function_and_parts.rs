// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for function_type_params, bound classes/siblings, and applied_bound_parts_in_view.

use super::*;

#[test]
fn function_type_params_covers_all_member_top_level_inner_and_empty_cases() {
    let mut fixture = TestDb::new();
    let (_, java_file) = fixture.add_java(
        "package p;
         class Host {
             int field = 0;
             Host() {}
             <C> Host(C c) {}
             void plain() {}
             <M> void generic() {
                 class Local {
                     int localField = 1;
                     Local() {}
                     <LC> Local(LC x) {}
                     void localPlain() {}
                     <LM> void localGeneric() {}
                 }
                 Object anon = new Object() {
                     void anonPlain() {}
                     <AM> void anonGeneric() {}
                 };
             }
         }",
    );
    let (_, kt_file) = fixture.add_kotlin(
        "package p
         fun plainTop() {}
         fun <TF> genericTop(x: TF) = x
         val plainTopProp = 1
         val <TP> TP.genericTopProp: Int get() = 0
         class KHost {
             val plainMemberProp = 1
             val <MP> MP.genericMemberProp: Int get() = 0
             fun hostFn() {
                 class KLocal {
                     val plainLocalProp = 1
                     val <LP> LP.genericLocalProp: Int get() = 0
                 }
             }
         }",
    );
    fixture.seal_workspace();
    let db = fixture.db();

    // Java class members: 0=field, 1=plain ctor, 2=generic ctor, 3=plain method, 4=generic method.
    assert!(
        function_type_params(
            db,
            FunctionLoc::of_member(db, java_file, ItemLoc::top_level(0), 0)
        )
        .is_none()
    );
    assert!(
        function_type_params(
            db,
            FunctionLoc::of_member(db, java_file, ItemLoc::top_level(0), 1)
        )
        .is_none()
    );
    let (ctor_tp, ctor_owner) = function_type_params(
        db,
        FunctionLoc::of_member(db, java_file, ItemLoc::top_level(0), 2),
    )
    .expect("generic ctor");
    assert_eq!(ctor_tp[0].name.as_str(), "C");
    assert!(matches!(
        ctor_owner.origin(db),
        DeclOrigin::MethodTypeParams {
            member_index: 2,
            ..
        }
    ));

    assert!(
        function_type_params(
            db,
            FunctionLoc::of_member(db, java_file, ItemLoc::top_level(0), 3)
        )
        .is_none()
    );
    let gen_fn = FunctionLoc::of_member(db, java_file, ItemLoc::top_level(0), 4);
    let (m_tp, m_owner) = function_type_params(db, gen_fn).expect("generic method");
    assert_eq!(m_tp[0].name.as_str(), "M");
    assert!(matches!(
        m_owner.origin(db),
        DeclOrigin::MethodTypeParams {
            member_index: 4,
            ..
        }
    ));

    // Inner local class: field -> None, plain ctor -> None, generic ctor -> Some,
    // plain method -> None, generic method -> Some.
    assert!(
        function_type_params(
            db,
            gen_fn.child(
                db,
                InnerStep {
                    class: InnerClass::Local(0),
                    member: InnerMember::Field(0),
                }
            )
        )
        .is_none()
    );
    assert!(
        function_type_params(
            db,
            gen_fn.child(
                db,
                InnerStep {
                    class: InnerClass::Local(0),
                    member: InnerMember::Method(0),
                }
            )
        )
        .is_none()
    );
    let (lc_tp, lc_owner) = function_type_params(
        db,
        gen_fn.child(
            db,
            InnerStep {
                class: InnerClass::Local(0),
                member: InnerMember::Method(1),
            },
        ),
    )
    .expect("local generic ctor");
    assert_eq!(lc_tp[0].name.as_str(), "LC");
    assert!(matches!(
        lc_owner.origin(db),
        DeclOrigin::InnerMethodTypeParams { .. }
    ));
    assert!(
        function_type_params(
            db,
            gen_fn.child(
                db,
                InnerStep {
                    class: InnerClass::Local(0),
                    member: InnerMember::Method(2),
                }
            )
        )
        .is_none()
    );
    let (lm_tp, lm_owner) = function_type_params(
        db,
        gen_fn.child(
            db,
            InnerStep {
                class: InnerClass::Local(0),
                member: InnerMember::Method(3),
            },
        ),
    )
    .expect("local generic method");
    assert_eq!(lm_tp[0].name.as_str(), "LM");
    assert!(matches!(
        lm_owner.origin(db),
        DeclOrigin::InnerMethodTypeParams { .. }
    ));

    // Inner anonymous class: plain method -> None, generic method -> Some.
    assert!(
        function_type_params(
            db,
            gen_fn.child(
                db,
                InnerStep {
                    class: InnerClass::Anonymous(0),
                    member: InnerMember::Method(0),
                }
            )
        )
        .is_none()
    );
    let (am_tp, am_owner) = function_type_params(
        db,
        gen_fn.child(
            db,
            InnerStep {
                class: InnerClass::Anonymous(0),
                member: InnerMember::Method(1),
            },
        ),
    )
    .expect("anon generic method");
    assert_eq!(am_tp[0].name.as_str(), "AM");
    assert!(matches!(
        am_owner.origin(db),
        DeclOrigin::InnerMethodTypeParams { .. }
    ));

    // Kotlin top-level functions and properties.
    assert!(
        function_type_params(
            db,
            FunctionLoc::of_member(db, kt_file, ItemLoc::top_level(0), 0)
        )
        .is_none()
    );
    let (tf_tp, _) = function_type_params(
        db,
        FunctionLoc::of_member(db, kt_file, ItemLoc::top_level(1), 0),
    )
    .expect("genericTop");
    assert_eq!(tf_tp[0].name.as_str(), "TF");
    assert!(
        function_type_params(
            db,
            FunctionLoc::of_member(db, kt_file, ItemLoc::top_level(2), 0)
        )
        .is_none()
    );
    let (tp_tp, _) = function_type_params(
        db,
        FunctionLoc::of_member(db, kt_file, ItemLoc::top_level(3), 0),
    )
    .expect("genericTopProp");
    assert_eq!(tp_tp[0].name.as_str(), "TP");

    // Kotlin class properties (top-level item 4: KHost; members 0=plainMemberProp, 1=genericMemberProp, 2=hostFn).
    assert!(
        function_type_params(
            db,
            FunctionLoc::of_member(db, kt_file, ItemLoc::top_level(4), 0)
        )
        .is_none()
    );
    let (mp_tp, _) = function_type_params(
        db,
        FunctionLoc::of_member(db, kt_file, ItemLoc::top_level(4), 1),
    )
    .expect("genericMemberProp");
    assert_eq!(mp_tp[0].name.as_str(), "MP");

    // Kotlin local class properties (plain -> None, generic -> Some).
    let host_fn = FunctionLoc::of_member(db, kt_file, ItemLoc::top_level(4), 2);
    assert!(
        function_type_params(
            db,
            host_fn.child(
                db,
                InnerStep {
                    class: InnerClass::Local(0),
                    member: InnerMember::Property(0),
                }
            )
        )
        .is_none()
    );
    let (lp_tp, lp_owner) = function_type_params(
        db,
        host_fn.child(
            db,
            InnerStep {
                class: InnerClass::Local(0),
                member: InnerMember::Accessor {
                    property: 1,
                    setter: false,
                },
            },
        ),
    )
    .expect("genericLocalProp");
    assert_eq!(lp_tp[0].name.as_str(), "LP");
    assert!(matches!(
        lp_owner.origin(db),
        DeclOrigin::InnerMethodTypeParams { .. }
    ));
}

#[test]
fn type_param_bound_classes_and_siblings_for_source_local_inner_and_function_bounds() {
    let mut fixture = TestDb::new();
    let (_, java_file) = fixture.add_java(
        "package p;
         class Base {}
         interface Iface {}
         class Box<X> {}
         class Outer<E> {
             <T extends Base & Iface, U extends T> void run() {
                 class Local<A extends Base & Iface, B extends A & C, C, D extends E> {
                     <M extends Box<Base> & Iface, N extends M> void inner() {}
                 }
             }
         }",
    );
    let (_, kt_file) = fixture.add_kotlin(
        "package p
         fun host() {
             class KtLocal<F : (Int) -> String>
         }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, java_file);
    let kt_view = ClassViewKey::of_file(db, kt_file);
    let base = resolve_type_id_in_view(db, view, "p", "Base").expect("Base");
    let iface = resolve_type_id_in_view(db, view, "p", "Iface").expect("Iface");
    let box_id = resolve_type_id_in_view(db, view, "p", "Box").expect("Box");

    // Source method type params.
    let run_fn = FunctionLoc::of_member(db, java_file, ItemLoc::top_level(3), 0);
    let (_, run_owner) = function_type_params(db, run_fn).expect("run params");
    assert_eq!(
        type_param_bound_classes(db, view, run_owner, 0).as_ref(),
        &[base, iface]
    );
    assert!(type_param_bound_siblings(db, view, run_owner, 0).is_empty());
    assert!(type_param_bound_classes(db, view, run_owner, 1).is_empty());
    assert_eq!(
        type_param_bound_siblings(db, view, run_owner, 1).as_ref(),
        &[0]
    );

    // Local class type params:
    // A extends Base & Iface -> classes [Base, Iface], siblings []
    // B extends A & C -> classes [], siblings [0, 2]
    // D extends E (enclosing class param) -> classes [], siblings [] (different owner!)
    let bwsm = function_body(db, run_fn);
    let local = local_class_type_id(db, &bwsm.body, run_fn, 0).expect("Local");
    assert_eq!(
        type_param_bound_classes(db, view, local, 0).as_ref(),
        &[base, iface]
    );
    assert!(type_param_bound_siblings(db, view, local, 0).is_empty());
    assert!(type_param_bound_classes(db, view, local, 1).is_empty());
    assert_eq!(
        type_param_bound_siblings(db, view, local, 1).as_ref(),
        &[0, 2]
    );
    assert!(type_param_bound_classes(db, view, local, 3).is_empty());
    assert!(type_param_bound_siblings(db, view, local, 3).is_empty());

    // Inner method type params.
    let inner_fn = run_fn.child(
        db,
        InnerStep {
            class: InnerClass::Local(0),
            member: InnerMember::Method(0),
        },
    );
    let (_, inner_owner) = function_type_params(db, inner_fn).expect("inner params");
    assert_eq!(
        type_param_bound_classes(db, view, inner_owner, 0).as_ref(),
        &[box_id, iface]
    );
    assert!(type_param_bound_siblings(db, view, inner_owner, 0).is_empty());
    assert!(type_param_bound_classes(db, view, inner_owner, 1).is_empty());
    assert_eq!(
        type_param_bound_siblings(db, view, inner_owner, 1).as_ref(),
        &[0]
    );

    // Kotlin local class with a function-type bound resolves Function1 in type_param_bound_classes.
    let kt_host_fn = FunctionLoc::of_member(db, kt_file, ItemLoc::top_level(0), 0);
    let kt_bwsm = function_body(db, kt_host_fn);
    let kt_local = local_class_type_id(db, &kt_bwsm.body, kt_host_fn, 0).expect("KtLocal");
    let kt_fn_classes = type_param_bound_classes(db, kt_view, kt_local, 0);
    assert_eq!(kt_fn_classes.len(), 1);
    assert_eq!(kt_fn_classes[0].fqn(db).display(), "kotlin.Function1");
}

#[test]
fn applied_bound_parts_in_view_handles_applied_functions_nested_intersections_and_non_applied() {
    let mut fixture = TestDb::new();
    let (_, java_file) = fixture.add_java("package p; class A {} class B {} class C {}");
    let (_, kt_file) = fixture.add_kotlin("package p; class K");
    fixture.seal_workspace();
    let db = fixture.db();
    let java_view = ClassViewKey::of_file(db, java_file);
    let kt_view = ClassViewKey::of_file(db, kt_file);

    let a_id = resolve_type_id_in_view(db, java_view, "p", "A").expect("A");
    let b_id = resolve_type_id_in_view(db, java_view, "p", "B").expect("B");
    let c_id = resolve_type_id_in_view(db, java_view, "p", "C").expect("C");
    let a = applied(db, a_id);
    let b = applied(db, b_id);
    let c = applied(db, c_id);

    // Direct Applied returns [ty].
    assert_eq!(applied_bound_parts_in_view(db, java_view, a), vec![a]);
    assert_eq!(applied_bound_parts_in_view(db, kt_view, a), vec![a]);

    // Function type: lowered to FunctionN / SuspendFunctionN in Kotlin view, empty in Java view.
    let fn_ty = Type::new(
        db,
        TypeKind::Function {
            receiver: Some(a),
            params: Box::new([b]),
            ret: c,
            suspend: false,
        },
        Nullability::NotNull,
    );
    assert!(applied_bound_parts_in_view(db, java_view, fn_ty).is_empty());
    let kt_fn_parts = applied_bound_parts_in_view(db, kt_view, fn_ty);
    assert_eq!(kt_fn_parts.len(), 1);
    let TypeKind::Applied { base, args, .. } = kt_fn_parts[0].kind(db) else {
        panic!("expected Function2 applied type");
    };
    assert_eq!(base.fqn(db).display(), "kotlin.Function2");
    assert_eq!(
        args.as_ref(),
        &[
            TypeArg::Invariant(a),
            TypeArg::Invariant(b),
            TypeArg::Invariant(c)
        ]
    );

    let suspend_fn = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([a]),
            ret: b,
            suspend: true,
        },
        Nullability::Nullable,
    );
    let susp_parts = applied_bound_parts_in_view(db, kt_view, suspend_fn);
    assert_eq!(susp_parts.len(), 1);
    assert_eq!(susp_parts[0].nullability(db), Nullability::Nullable);
    assert!(matches!(
        susp_parts[0].kind(db),
        TypeKind::Applied { base, .. } if base.fqn(db).display() == "kotlin.coroutines.SuspendFunction1"
    ));

    // Nested intersections with duplicate entries flatten in order and deduplicate.
    let tp = Type::new(
        db,
        TypeKind::TypeParam {
            owner: a_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let inner_inter = Type::new(
        db,
        TypeKind::Intersection(Box::new([b, a, tp])),
        Nullability::NotNull,
    );
    let outer_inter = Type::new(
        db,
        TypeKind::Intersection(Box::new([a, inner_inter, fn_ty, b, c])),
        Nullability::NotNull,
    );
    // In Java view: fn_ty and tp are skipped, duplicates of a and b removed -> [a, b, c].
    assert_eq!(
        applied_bound_parts_in_view(db, java_view, outer_inter),
        vec![a, b, c]
    );
    // In Kotlin view: fn_ty lowers to Function2<A, B, C> in position -> [a, b, Function2, c].
    let kt_inter_parts = applied_bound_parts_in_view(db, kt_view, outer_inter);
    assert_eq!(kt_inter_parts, vec![a, b, kt_fn_parts[0], c]);

    // Non-applied, non-intersection types return empty.
    for non_applied in [
        Type::new_primitive(db, PrimitiveType::Int),
        Type::new_unit(db),
        Type::new_error(db),
        Type::null_type(db),
        Type::new(db, TypeKind::Array(a), Nullability::NotNull),
        tp,
    ] {
        assert!(
            applied_bound_parts_in_view(db, java_view, non_applied).is_empty(),
            "expected empty for {:?}",
            non_applied.kind(db)
        );
        assert!(
            applied_bound_parts_in_view(db, kt_view, non_applied).is_empty(),
            "expected empty in Kotlin view for {:?}",
            non_applied.kind(db)
        );
    }
}
