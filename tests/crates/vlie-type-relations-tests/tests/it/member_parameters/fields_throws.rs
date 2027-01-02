// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_mocks::classpath::{
    ClassFileBuilder, ClassSpec, FieldSpec, MethodSpec, install_memory_classpath,
};

use super::*;

// ============================================================================
// member_field_type
// ============================================================================

#[test]
fn member_field_type_covers_java_fields_generics_wildcards_inner_enums_and_negative_cases() {
    let (tdb, file) = java_workspace(
        "package p;\n\
         import java.util.List;\n\
         class Box<T extends Number> {\n\
             T value;\n\
             List<T> items;\n\
             int count;\n\
             Missing broken;\n\
             void notAField() {}\n\
         }\n\
         class IntBox extends Box<Integer> {}\n\
         class SubBox<X extends Number> extends Box<X> {}\n\
         class RawBox extends Box {}\n\
         class Outer<K> {\n\
             class Inner {\n\
                 K key;\n\
             }\n\
         }\n\
         enum Direction { NORTH, SOUTH }\n\
         class Unrelated {}\n",
    );
    let db = tdb.db();
    let fim = fim_of(db, file);
    let view = view_of(db, file);

    let box_id = class_id(db, view, "p", "Box");
    let int_box_id = class_id(db, view, "p", "IntBox");
    let sub_box_id = class_id(db, view, "p", "SubBox");
    let raw_box_id = class_id(db, view, "p", "RawBox");
    let outer_id = class_id(db, view, "p", "Outer");
    let inner_id = nested_id(db, view, outer_id, "Inner");
    let dir_id = class_id(db, view, "p", "Direction");
    let unrelated_id = class_id(db, view, "p", "Unrelated");
    let list_id = class_id(db, view, "java.util", "List");
    let number_id = class_id(db, view, "java.lang", "Number");
    let integer_id = class_id(db, view, "java.lang", "Integer");
    let long_id = class_id(db, view, "java.lang", "Long");
    let string_id = class_id(db, view, "java.lang", "String");

    let value_idx = member_index(db, view, box_id, "value");
    let items_idx = member_index(db, view, box_id, "items");
    let count_idx = member_index(db, view, box_id, "count");
    let broken_idx = member_index(db, view, box_id, "broken");
    let method_idx = member_index(db, view, box_id, "notAField");

    // Box<Integer>.value -> Integer!; Box<Integer>.count -> int.
    let box_integer = applied(
        db,
        box_id,
        &[TypeArg::Invariant(bare(db, integer_id))],
        None,
        Nullability::NotNull,
    );
    assert_eq!(
        member_field_type(db, &fim, box_integer, box_id, value_idx),
        Some(unknown_bare(db, integer_id))
    );
    assert_eq!(
        member_field_type(db, &fim, box_integer, box_id, count_idx),
        Some(Type::new_primitive(db, PrimitiveType::Int))
    );
    assert_eq!(
        member_field_type(db, &fim, box_integer, box_id, items_idx),
        Some(applied(
            db,
            list_id,
            &[TypeArg::Invariant(unknown_bare(db, integer_id))],
            None,
            Nullability::Unknown
        ))
    );

    // Covariant wildcard receiver Box<? extends Number>.value -> Number!.
    let box_cov = applied(
        db,
        box_id,
        &[TypeArg::Covariant(bare(db, number_id))],
        None,
        Nullability::NotNull,
    );
    assert_eq!(
        member_field_type(db, &fim, box_cov, box_id, value_idx),
        Some(unknown_bare(db, number_id))
    );

    // Contravariant and Star receivers map T to Error -> None for T, still Some(int) for count!
    let box_contra = applied(
        db,
        box_id,
        &[TypeArg::Contravariant(bare(db, integer_id))],
        None,
        Nullability::NotNull,
    );
    let box_star = applied(db, box_id, &[TypeArg::Star], None, Nullability::NotNull);
    assert_eq!(
        member_field_type(db, &fim, box_contra, box_id, value_idx),
        None
    );
    assert_eq!(
        member_field_type(db, &fim, box_star, box_id, value_idx),
        None
    );
    assert_eq!(
        member_field_type(db, &fim, box_star, box_id, count_idx),
        Some(Type::new_primitive(db, PrimitiveType::Int))
    );

    // Inherited substituted fields: IntBox, SubBox<Long>, RawBox.
    assert_eq!(
        member_field_type(db, &fim, bare(db, int_box_id), box_id, value_idx),
        Some(unknown_bare(db, integer_id))
    );
    let sub_box_long = applied(
        db,
        sub_box_id,
        &[TypeArg::Invariant(bare(db, long_id))],
        None,
        Nullability::NotNull,
    );
    assert_eq!(
        member_field_type(db, &fim, sub_box_long, box_id, value_idx),
        Some(unknown_bare(db, long_id))
    );
    assert_eq!(
        member_field_type(db, &fim, bare(db, raw_box_id), box_id, value_idx),
        Some(unknown_bare(db, number_id))
    );

    // Inner class field referencing enclosing class type parameter K.
    let key_idx = member_index(db, view, inner_id, "key");
    let outer_str = applied(
        db,
        outer_id,
        &[TypeArg::Invariant(bare(db, string_id))],
        None,
        Nullability::NotNull,
    );
    let inner_recv = applied(db, inner_id, &[], Some(outer_str), Nullability::NotNull);
    assert_eq!(
        member_field_type(db, &fim, inner_recv, inner_id, key_idx),
        Some(unknown_bare(db, string_id))
    );

    // Enum constant yields NotNull owner enum type.
    let north_idx = member_index(db, view, dir_id, "NORTH");
    assert_eq!(
        member_field_type(db, &fim, bare(db, dir_id), dir_id, north_idx),
        Some(bare(db, dir_id))
    );

    // Negative cases: broken field type, method, out-of-bounds, unrelated receiver, non-applied receiver.
    assert_eq!(
        member_field_type(db, &fim, box_integer, box_id, broken_idx),
        None
    );
    assert_eq!(
        member_field_type(db, &fim, box_integer, box_id, method_idx),
        None
    );
    assert_eq!(member_field_type(db, &fim, box_integer, box_id, 99), None);
    assert_eq!(
        member_field_type(db, &fim, bare(db, unrelated_id), box_id, value_idx),
        None
    );
    assert_eq!(
        member_field_type(
            db,
            &fim,
            Type::new_primitive(db, PrimitiveType::Int),
            box_id,
            value_idx
        ),
        None
    );
}

#[test]
fn member_field_type_covers_kotlin_properties_local_anonymous_and_bytecode_fields() {
    let mut tdb = TestDb::new();
    let _reader = install_memory_classpath(
        tdb.db_mut(),
        &[(
            "lib/Holder",
            ClassFileBuilder::build(
                &ClassSpec::new("lib/Holder")
                    .sig("<T:Ljava/lang/Object;>Ljava/lang/Object;")
                    .fields(&[
                        FieldSpec::new("item", "Ljava/lang/Object;").sig("TT;"),
                        FieldSpec::new("size", "I"),
                    ])
                    .methods(&[MethodSpec::new("get", "()Ljava/lang/Object;")]),
            ),
        )],
    );
    tdb.add_java(JAVA_STD_STUBS);
    let (java_sf, java_file) = tdb.add_java(
        "package p;\n\
         class Host {\n\
             void m() {\n\
                 class Local { String tag; void f() {} }\n\
                 new Object() { int flag; };\n\
             }\n\
         }\n",
    );
    tdb.add_kotlin("package kotlin\nclass Any\nclass String\nclass Int\n");
    let (_, kt_file) = tdb.add_kotlin(
        "package k\n\
         class KBox<T>(val explicit: T) {\n\
             val label: String = \"ok\"\n\
             val inferred = 42\n\
         }\n",
    );
    tdb.seal_workspace();
    let db = tdb.db();
    let jfim = fim_of(db, java_file);
    let kfim = fim_of(db, kt_file);
    let jview = view_of(db, java_file);
    let kview = view_of(db, kt_file);

    // Bytecode fields on generic lib.Holder<String>.
    let holder = classpath_type_id(db, "lib", "Holder").expect("lib.Holder");
    let item_idx = member_index(db, jview, holder, "item");
    let size_idx = member_index(db, jview, holder, "size");
    let get_idx = member_index(db, jview, holder, "get");
    let str_id = class_id(db, jview, "java.lang", "String");
    let str_ty = bare(db, str_id);
    let holder_str = applied(
        db,
        holder,
        &[TypeArg::Invariant(str_ty)],
        None,
        Nullability::NotNull,
    );
    assert_eq!(
        member_field_type(db, &jfim, holder_str, holder, item_idx),
        Some(unknown_bare(db, str_id))
    );
    assert_eq!(
        member_field_type(db, &jfim, holder_str, holder, size_idx),
        Some(Type::new_primitive(db, PrimitiveType::Int))
    );
    assert_eq!(
        member_field_type(db, &jfim, holder_str, holder, get_idx),
        None
    );

    // Local & anonymous class fields.
    let (func, bwsm) = body_with_local_class(db, java_sf);
    let local = local_class_type_id(db, &bwsm.body, func, 0).expect("Local");
    let anon = anonymous_class_type_id(db, func, 0);
    let tag_idx = local_member_index(db, local, "tag");
    let f_idx = local_member_index(db, local, "f");
    let flag_idx = local_member_index(db, anon, "flag");
    assert_eq!(
        member_field_type(db, &jfim, bare(db, local), local, tag_idx),
        Some(unknown_bare(db, class_id(db, jview, "java.lang", "String")))
    );
    assert_eq!(
        member_field_type(db, &jfim, bare(db, local), local, f_idx),
        None
    );
    assert_eq!(
        member_field_type(db, &jfim, bare(db, anon), anon, flag_idx),
        Some(Type::new_primitive(db, PrimitiveType::Int))
    );

    // Kotlin properties: explicit type substituted, inferred without type_ref returns None.
    let kbox = class_id(db, kview, "k", "KBox");
    let explicit_idx = member_index(db, kview, kbox, "explicit");
    let label_idx = member_index(db, kview, kbox, "label");
    let inferred_idx = member_index(db, kview, kbox, "inferred");
    let k_int = builtin(db, kview, "Int");
    let kbox_int = applied(
        db,
        kbox,
        &[TypeArg::Invariant(k_int)],
        None,
        Nullability::NotNull,
    );
    assert_eq!(
        member_field_type(db, &kfim, kbox_int, kbox, explicit_idx),
        Some(k_int.with_top_nullability(db, Nullability::Unknown))
    );
    assert!(member_field_type(db, &kfim, kbox_int, kbox, label_idx).is_some());
    assert_eq!(
        member_field_type(db, &kfim, kbox_int, kbox, inferred_idx),
        None
    );
}

// ============================================================================
// member_throws
// ============================================================================

#[test]
fn member_throws_covers_concrete_generic_class_raw_subclass_method_renaming_and_bytecode() {
    let mut tdb = TestDb::new();
    let _reader = install_memory_classpath(
        tdb.db_mut(),
        &[(
            "lib/Throwing",
            ClassFileBuilder::build(
                &ClassSpec::new("lib/Throwing")
                    .sig("<E:Ljava/lang/Exception;>Ljava/lang/Object;")
                    .methods(&[MethodSpec::new("call", "()V")
                        .sig("()V^TE;")
                        .exceptions(&["java/lang/Exception"])]),
            ),
        )],
    );
    tdb.add_java(JAVA_STD_STUBS);
    let (_, file) = tdb.add_java(
        "package p;\n\
         class ExA extends Exception {}\n\
         class ExB extends Exception {}\n\
         class Base<E extends Exception> {\n\
             void quiet() {}\n\
             void fixed() throws ExA, ExB {}\n\
             void byClass() throws E {}\n\
             <M extends Exception> void byMethod() throws M {}\n\
             void broken() throws MissingEx {}\n\
         }\n\
         class Sub extends Base<ExA> {\n\
             void quiet() {}\n\
             void byClass() throws ExA {}\n\
             <X extends Exception> void byMethod() throws X {}\n\
             <Y extends RuntimeException> void badBounds() throws Y {}\n\
             void nonGenericOverride() {}\n\
         }\n\
         class RawSub extends Base {\n\
             void byClass() throws Exception {}\n\
         }\n\
         class BcSub extends lib.Throwing<ExB> {\n\
             public void call() throws ExB {}\n\
         }\n\
         class Unrelated {}\n",
    );
    tdb.seal_workspace();
    let db = tdb.db();
    let fim = fim_of(db, file);
    let view = view_of(db, file);

    let base = class_id(db, view, "p", "Base");
    let sub = class_id(db, view, "p", "Sub");
    let raw_sub = class_id(db, view, "p", "RawSub");
    let bc_sub = class_id(db, view, "p", "BcSub");
    let unrelated = class_id(db, view, "p", "Unrelated");
    let throwing = classpath_type_id(db, "lib", "Throwing").expect("lib.Throwing");

    let ex_a = unknown_bare(db, class_id(db, view, "p", "ExA"));
    let ex_b = unknown_bare(db, class_id(db, view, "p", "ExB"));
    let exception = unknown_bare(db, class_id(db, view, "java.lang", "Exception"));

    let sub_quiet_mp =
        member_parameters(db, &fim, sub, sub, member_index(db, view, sub, "quiet")).unwrap();
    let sub_by_class_mp =
        member_parameters(db, &fim, sub, sub, member_index(db, view, sub, "byClass")).unwrap();
    let sub_by_method_mp =
        member_parameters(db, &fim, sub, sub, member_index(db, view, sub, "byMethod")).unwrap();
    let sub_bad_bounds_mp =
        member_parameters(db, &fim, sub, sub, member_index(db, view, sub, "badBounds")).unwrap();
    let sub_non_gen_mp = member_parameters(
        db,
        &fim,
        sub,
        sub,
        member_index(db, view, sub, "nonGenericOverride"),
    )
    .unwrap();

    // Empty throws and concrete multiple exceptions.
    assert_eq!(
        member_throws(
            db,
            &fim,
            sub,
            &sub_quiet_mp,
            base,
            member_index(db, view, base, "quiet")
        ),
        Some(vec![])
    );
    assert_eq!(
        member_throws(
            db,
            &fim,
            sub,
            &sub_quiet_mp,
            base,
            member_index(db, view, base, "fixed")
        ),
        Some(vec![ex_a, ex_b])
    );

    // Generic class type param E substituted to ExA in Sub, erased to Exception in RawSub.
    let base_by_class = member_index(db, view, base, "byClass");
    assert_eq!(
        member_throws(db, &fim, sub, &sub_by_class_mp, base, base_by_class),
        Some(vec![ex_a])
    );
    let raw_by_class_mp = member_parameters(
        db,
        &fim,
        raw_sub,
        raw_sub,
        member_index(db, view, raw_sub, "byClass"),
    )
    .unwrap();
    assert_eq!(
        member_throws(db, &fim, raw_sub, &raw_by_class_mp, base, base_by_class),
        Some(vec![exception])
    );

    // Generic method type param M renamed to overriding method's X.
    let base_by_method = member_index(db, view, base, "byMethod");
    let renamed = member_throws(db, &fim, sub, &sub_by_method_mp, base, base_by_method)
        .expect("renamed throws");
    assert_eq!(renamed.len(), 1);
    assert_eq!(
        renamed[0],
        tp(
            db,
            sub_by_method_mp.method_owner.expect("sub method owner"),
            0,
            Nullability::Unknown
        )
    );

    // Mismatched method bounds -> None.
    assert_eq!(
        member_throws(db, &fim, sub, &sub_bad_bounds_mp, base, base_by_method),
        None
    );

    // Non-generic overriding method leaves base method's type variable rigid (unrenamed).
    let base_method_owner =
        method_type_param_owner(db, file, base, base_by_method).expect("base method owner");
    let rigid =
        member_throws(db, &fim, sub, &sub_non_gen_mp, base, base_by_method).expect("rigid throws");
    assert_eq!(
        rigid,
        vec![tp(db, base_method_owner, 0, Nullability::Unknown)]
    );

    // Bytecode generic throws substituted in Java subclass.
    let bc_call_idx = member_index(db, view, throwing, "call");
    let bc_sub_mp = member_parameters(
        db,
        &fim,
        bc_sub,
        bc_sub,
        member_index(db, view, bc_sub, "call"),
    )
    .unwrap();
    assert_eq!(
        member_throws(db, &fim, bc_sub, &bc_sub_mp, throwing, bc_call_idx),
        Some(vec![ex_b])
    );

    // Unresolved exception and unrelated class return None.
    assert_eq!(
        member_throws(
            db,
            &fim,
            sub,
            &sub_quiet_mp,
            base,
            member_index(db, view, base, "broken")
        ),
        None
    );
    assert_eq!(
        member_throws(db, &fim, unrelated, &sub_quiet_mp, base, base_by_class),
        None
    );
}
