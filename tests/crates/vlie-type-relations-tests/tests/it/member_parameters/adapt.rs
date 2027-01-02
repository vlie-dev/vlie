// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_mocks::classpath::{ClassFileBuilder, ClassSpec, install_memory_classpath};

use super::*;

// ============================================================================
// Migrated tests from vlie-inference-tests/tests/it/member_parameters.rs
// ============================================================================

#[test]
fn adapt_member_type_preserves_platform_nullability_on_method_type_params() {
    let mut tdb = TestDb::new();
    let (_, java_file) =
        tdb.add_java("package p;\npublic interface Readable {\n    <T> T get(int index);\n}\n");
    let (_, kt_file) = tdb.add_kotlin(
        "class Row : p.Readable {\n    override fun <U : Any?> get(index: Int): U? = null\n}\n",
    );
    tdb.seal_workspace();

    let db = tdb.db();
    let view = ClassViewKey::of_file(db, kt_file);
    let java_owner = resolve_type_id_in_view(db, view, "p", "Readable").expect("p.Readable");
    let kt_owner = resolve_type_id_in_view(db, view, "", "Row").expect("Row");
    let from_method_owner =
        method_type_param_owner(db, java_file, java_owner, 0).expect("from method");
    let to_method_owner = method_type_param_owner(db, kt_file, kt_owner, 0).expect("to method");

    for nullability in [
        Nullability::Unknown,
        Nullability::NotNull,
        Nullability::Nullable,
    ] {
        let ty = Type::new(
            db,
            TypeKind::TypeParam {
                owner: from_method_owner,
                index: 0,
            },
            nullability,
        );
        let adapted = adapt_member_type(
            db,
            MemberRef {
                file: java_file,
                owner: java_owner,
                index: 0,
            },
            MemberRef {
                file: kt_file,
                owner: kt_owner,
                index: 0,
            },
            ty,
        )
        .expect("adapted type");
        assert_eq!(
            adapted,
            Type::new(
                db,
                TypeKind::TypeParam {
                    owner: to_method_owner,
                    index: 0,
                },
                nullability,
            ),
            "{nullability:?}"
        );
    }
}

#[test]
fn adapt_member_type_allows_method_type_params_without_subtyping_between_owners() {
    let mut tdb = TestDb::new();
    let (_, java_file) =
        tdb.add_java("package p;\npublic interface Readable {\n    <T> T get(int index);\n}\n");
    let (_, kt_file) = tdb.add_kotlin(
        "class Row<X> : p.Readable {\n    override fun <U : Any?> get(index: Int): U? = null\n}\n",
    );
    tdb.seal_workspace();

    let db = tdb.db();
    let view = ClassViewKey::of_file(db, kt_file);
    let java_owner = resolve_type_id_in_view(db, view, "p", "Readable").expect("p.Readable");
    let kt_owner = resolve_type_id_in_view(db, view, "", "Row").expect("Row");
    let java_method_owner =
        method_type_param_owner(db, java_file, java_owner, 0).expect("java method");
    let kt_method_owner = method_type_param_owner(db, kt_file, kt_owner, 0).expect("kt method");

    // Adapting in the reverse direction (Row -> Readable, where Readable
    // is not a subtype of Row) still succeeds for a method type param `U`.
    let method_tp = Type::new(
        db,
        TypeKind::TypeParam {
            owner: kt_method_owner,
            index: 0,
        },
        Nullability::NotNull,
    );
    let adapted = adapt_member_type(
        db,
        MemberRef {
            file: kt_file,
            owner: kt_owner,
            index: 0,
        },
        MemberRef {
            file: java_file,
            owner: java_owner,
            index: 0,
        },
        method_tp,
    );
    assert_eq!(
        adapted,
        Some(Type::new(
            db,
            TypeKind::TypeParam {
                owner: java_method_owner,
                index: 0,
            },
            Nullability::NotNull,
        ))
    );

    // Adapting `Row`'s own class type parameter `X` to `Readable` (not a
    // subtype of `Row`) still returns `None`.
    let class_tp = Type::new(
        db,
        TypeKind::TypeParam {
            owner: kt_owner,
            index: 0,
        },
        Nullability::NotNull,
    );
    assert_eq!(
        adapt_member_type(
            db,
            MemberRef {
                file: kt_file,
                owner: kt_owner,
                index: 0,
            },
            MemberRef {
                file: java_file,
                owner: java_owner,
                index: 0,
            },
            class_tp,
        ),
        None
    );
}

// ============================================================================
// adapt_member_type, kotlin_member_type, resolve_member_type_ref, resolve_kotlin_member_type_ref
// ============================================================================

#[test]
fn adapt_member_type_covers_class_substitution_raw_erasure_enclosing_and_method_erasure() {
    let (tdb, file) = java_workspace(
        "package p;\n\
         import java.util.List;\n\
         class Base<T extends Number> {\n\
             <M extends CharSequence> void m(T a, M b) {}\n\
         }\n\
         class Sub extends Base<Integer> {\n\
             <U extends CharSequence> void m(Integer a, U b) {}\n\
             void rawOverride(Integer a, CharSequence b) {}\n\
         }\n\
         class RawSub extends Base {\n\
             void m(Number a, CharSequence b) {}\n\
         }\n\
         class Outer<K> {\n\
             class Inner {\n\
                 void use(K k) {}\n\
             }\n\
         }\n\
         class SubOuter extends Outer<String> {\n\
             class SubInner extends Inner {\n\
                 void use(String k) {}\n\
             }\n\
         }\n\
         class Unrelated {\n\
             void f() {}\n\
         }\n",
    );
    let db = tdb.db();
    let view = view_of(db, file);

    let base = class_id(db, view, "p", "Base");
    let sub = class_id(db, view, "p", "Sub");
    let raw_sub = class_id(db, view, "p", "RawSub");
    let outer = class_id(db, view, "p", "Outer");
    let inner = nested_id(db, view, outer, "Inner");
    let sub_outer = class_id(db, view, "p", "SubOuter");
    let sub_inner = nested_id(db, view, sub_outer, "SubInner");
    let unrelated = class_id(db, view, "p", "Unrelated");
    let list_id = class_id(db, view, "java.util", "List");
    let string_id = class_id(db, view, "java.lang", "String");
    let integer_id = class_id(db, view, "java.lang", "Integer");
    let number_id = class_id(db, view, "java.lang", "Number");
    let char_seq_id = class_id(db, view, "java.lang", "CharSequence");

    let base_m = MemberRef {
        file,
        owner: base,
        index: member_index(db, view, base, "m"),
    };
    let sub_m = MemberRef {
        file,
        owner: sub,
        index: member_index(db, view, sub, "m"),
    };
    let sub_raw_ov = MemberRef {
        file,
        owner: sub,
        index: member_index(db, view, sub, "rawOverride"),
    };
    let raw_sub_m = MemberRef {
        file,
        owner: raw_sub,
        index: member_index(db, view, raw_sub, "m"),
    };
    let unrelated_f = MemberRef {
        file,
        owner: unrelated,
        index: member_index(db, view, unrelated, "f"),
    };

    // Concrete type without type params returns unchanged even across unrelated owners.
    let concrete = bare(db, string_id);
    assert_eq!(
        adapt_member_type(db, base_m, unrelated_f, concrete),
        Some(concrete)
    );

    // Same MemberRef returns the type unchanged.
    let base_t = tp(db, base, 0, Nullability::NotNull);
    assert_eq!(adapt_member_type(db, base_m, base_m, base_t), Some(base_t));

    // Subclass substitutes Base::T -> Integer inside List<T>.
    let list_of_t = applied(
        db,
        list_id,
        &[TypeArg::Invariant(base_t)],
        None,
        Nullability::NotNull,
    );
    let adapted_list = adapt_member_type(db, base_m, sub_m, list_of_t).expect("List<Integer>");
    assert!(matches!(
        adapted_list.kind(db),
        TypeKind::Applied { base: b, args, .. }
            if *b == list_id
            && matches!(args[0].inner().unwrap().kind(db), TypeKind::Applied { base: elem, .. } if *elem == integer_id)
    ));

    // Raw subclass erases Base::T -> Number and List<T> -> raw List.
    let adapted_raw_t = adapt_member_type(db, base_m, raw_sub_m, base_t).expect("erased T");
    assert!(matches!(
        adapted_raw_t.kind(db),
        TypeKind::Applied { base: b, args, .. } if *b == number_id && args.is_empty()
    ));
    let adapted_raw_list =
        adapt_member_type(db, base_m, raw_sub_m, list_of_t).expect("erased List");
    assert!(matches!(
        adapted_raw_list.kind(db),
        TypeKind::Applied { base: b, args, .. } if *b == list_id && args.is_empty()
    ));

    // Adapting generic method type param M to a non-generic override erases M to CharSequence.
    let base_m_owner = method_type_param_owner(db, file, base, base_m.index).expect("base m owner");
    let method_m = tp(db, base_m_owner, 0, Nullability::NotNull);
    let erased_m =
        adapt_member_type(db, base_m, sub_raw_ov, method_m).expect("erased method param");
    assert!(matches!(
        erased_m.kind(db),
        TypeKind::Applied { base: b, args, .. } if *b == char_seq_id && args.is_empty()
    ));

    // Enclosing class type param K substituted from Outer<String>.Inner -> SubOuter.SubInner.
    let inner_use = MemberRef {
        file,
        owner: inner,
        index: member_index(db, view, inner, "use"),
    };
    let sub_inner_use = MemberRef {
        file,
        owner: sub_inner,
        index: member_index(db, view, sub_inner, "use"),
    };
    let outer_k = tp(db, outer, 0, Nullability::NotNull);
    let adapted_k =
        adapt_member_type(db, inner_use, sub_inner_use, outer_k).expect("adapted enclosing K");
    assert!(matches!(
        adapted_k.kind(db),
        TypeKind::Applied { base: b, .. } if *b == string_id
    ));
    // Unrelated owner with enclosing type param returns None.
    assert_eq!(adapt_member_type(db, inner_use, unrelated_f, outer_k), None);
}

#[test]
fn kotlin_member_type_preserves_nullability_and_substitutes_receiver_args() {
    let mut tdb = TestDb::new();
    let _reader = install_memory_classpath(
        tdb.db_mut(),
        &[(
            "lib/Bin",
            ClassFileBuilder::build(&ClassSpec::new("lib/Bin")),
        )],
    );
    tdb.add_java(JAVA_STD_STUBS);
    tdb.add_kotlin("package kotlin\nclass Any\nclass String\nclass Int\n");
    let (_, kt_file) = tdb.add_kotlin(
        "package k\n\
         class Box<T>\n\
         class Pair<A, B>\n",
    );
    tdb.seal_workspace();
    let db = tdb.db();
    let view = view_of(db, kt_file);

    let box_id = class_id(db, view, "k", "Box");
    let pair_id = class_id(db, view, "k", "Pair");
    let k_string = builtin(db, view, "String");
    let k_string_null = k_string.or_null(db);
    let k_int = builtin(db, view, "Int");

    // Box<String> with TypeRef T -> String (NotNull), TypeRef T? -> String? (Nullable).
    let box_str = applied(
        db,
        box_id,
        &[TypeArg::Invariant(k_string)],
        None,
        Nullability::NotNull,
    );
    let ref_t = ref_named(&[], "T", vec![], Nullability::NotNull);
    let ref_t_null = ref_named(&[], "T", vec![], Nullability::Nullable);
    let ref_box_t_null = ref_named(&[], "Box", vec![ref_t_null.clone()], Nullability::NotNull);
    let ref_missing = ref_named(&[], "NoSuchType", vec![], Nullability::NotNull);

    assert_eq!(
        kotlin_member_type(db, view, box_str, &ref_t),
        Some(k_string)
    );
    assert_eq!(
        kotlin_member_type(db, view, box_str, &ref_t_null),
        Some(k_string_null)
    );
    assert_eq!(
        kotlin_member_type(db, view, box_str, &ref_box_t_null),
        Some(applied(
            db,
            box_id,
            &[TypeArg::Invariant(k_string_null)],
            None,
            Nullability::NotNull
        ))
    );

    // Covariant receiver Box<out Int> substitutes T -> Int.
    let box_out_int = applied(
        db,
        box_id,
        &[TypeArg::Covariant(k_int)],
        None,
        Nullability::NotNull,
    );
    assert_eq!(
        kotlin_member_type(db, view, box_out_int, &ref_t),
        Some(k_int)
    );

    // Star receiver leaves T as Box::T (not substituted to Error).
    let box_star = applied(db, box_id, &[TypeArg::Star], None, Nullability::NotNull);
    assert_eq!(
        kotlin_member_type(db, view, box_star, &ref_t),
        Some(tp(db, box_id, 0, Nullability::NotNull))
    );

    // Pair<String, Int> resolves B -> Int.
    let pair_recv = applied(
        db,
        pair_id,
        &[TypeArg::Invariant(k_string), TypeArg::Invariant(k_int)],
        None,
        Nullability::NotNull,
    );
    let ref_b = ref_named(&[], "B", vec![], Nullability::NotNull);
    assert_eq!(kotlin_member_type(db, view, pair_recv, &ref_b), Some(k_int));

    // Unresolved TypeRef, non-applied receiver, and bytecode receiver return None.
    assert_eq!(kotlin_member_type(db, view, box_str, &ref_missing), None);
    assert_eq!(
        kotlin_member_type(
            db,
            view,
            Type::new_primitive(db, PrimitiveType::Int),
            &ref_t
        ),
        None
    );
    let bin = classpath_type_id(db, "lib", "Bin").expect("lib.Bin");
    assert_eq!(kotlin_member_type(db, view, bare(db, bin), &ref_t), None);
}

#[test]
fn resolve_member_type_ref_strips_nullability_while_resolve_kotlin_member_type_ref_preserves_it() {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_STD_STUBS);
    tdb.add_java(JAVA_UTIL_STUBS);
    let (_, java_file) = tdb.add_java(
        "package p;\n\
         import java.util.List;\n\
         class Outer<K> {\n\
             int field;\n\
             class Inner<V> {\n\
                 <M> void work(K k, V v, M m) {}\n\
             }\n\
         }\n",
    );
    let (_, kt_file) = tdb.add_kotlin(
        "package k\n\
         class KHost<T> {\n\
             val prop: Int = 1\n\
             fun <U> check(x: T, y: U) {}\n\
         }\n",
    );
    tdb.seal_workspace();
    let db = tdb.db();
    let jfim = fim_of(db, java_file);
    let kfim = fim_of(db, kt_file);
    let jview = view_of(db, java_file);
    let kview = view_of(db, kt_file);

    // Java resolve_member_type_ref resolves enclosing K, class V, method M, and strips nullability.
    let outer = class_id(db, jview, "p", "Outer");
    let inner = nested_id(db, jview, outer, "Inner");
    let work_idx = member_index(db, jview, inner, "work");
    let field_idx = member_index(db, jview, outer, "field");
    let work_m_owner = method_type_param_owner(db, java_file, inner, work_idx).expect("work M");

    let ref_k = ref_named(&[], "K", vec![], Nullability::NotNull);
    let ref_v = ref_named(&[], "V", vec![], Nullability::Nullable);
    let ref_m = ref_named(&[], "M", vec![], Nullability::NotNull);
    let ref_list_m = ref_named(&[], "List", vec![ref_m.clone()], Nullability::NotNull);
    let ref_missing = ref_named(&[], "UnknownX", vec![], Nullability::NotNull);

    assert_eq!(
        resolve_member_type_ref(db, &jfim, inner, work_idx, &ref_k),
        Some(tp(db, outer, 0, Nullability::Unknown))
    );
    assert_eq!(
        resolve_member_type_ref(db, &jfim, inner, work_idx, &ref_v),
        Some(tp(db, inner, 0, Nullability::Unknown))
    );
    assert_eq!(
        resolve_member_type_ref(db, &jfim, inner, work_idx, &ref_m),
        Some(tp(db, work_m_owner, 0, Nullability::Unknown))
    );
    let resolved_list =
        resolve_member_type_ref(db, &jfim, inner, work_idx, &ref_list_m).expect("List<M>");
    assert_eq!(resolved_list.nullability(db), Nullability::Unknown);
    assert_eq!(
        resolve_member_type_ref(db, &jfim, inner, work_idx, &ref_missing),
        None
    );
    assert_eq!(
        resolve_member_type_ref(db, &jfim, outer, field_idx, &ref_k),
        None
    );

    // Kotlin resolve_kotlin_member_type_ref preserves NotNull vs Nullable!
    let khost = class_id(db, kview, "k", "KHost");
    let check_idx = member_index(db, kview, khost, "check");
    let prop_idx = member_index(db, kview, khost, "prop");
    let check_u_owner = method_type_param_owner(db, kt_file, khost, check_idx).expect("check U");

    let ref_t_nn = ref_named(&[], "T", vec![], Nullability::NotNull);
    let ref_t_null = ref_named(&[], "T", vec![], Nullability::Nullable);
    let ref_u_nn = ref_named(&[], "U", vec![], Nullability::NotNull);
    let ref_u_null = ref_named(&[], "U", vec![], Nullability::Nullable);

    assert_eq!(
        resolve_kotlin_member_type_ref(db, &kfim, khost, check_idx, &ref_t_nn),
        Some(tp(db, khost, 0, Nullability::NotNull))
    );
    assert_eq!(
        resolve_kotlin_member_type_ref(db, &kfim, khost, check_idx, &ref_t_null),
        Some(tp(db, khost, 0, Nullability::Nullable))
    );
    assert_eq!(
        resolve_kotlin_member_type_ref(db, &kfim, khost, check_idx, &ref_u_nn),
        Some(tp(db, check_u_owner, 0, Nullability::NotNull))
    );
    assert_eq!(
        resolve_kotlin_member_type_ref(db, &kfim, khost, check_idx, &ref_u_null),
        Some(tp(db, check_u_owner, 0, Nullability::Nullable))
    );
    // Contrast: resolve_member_type_ref strips Kotlin nullability to Unknown!
    assert_eq!(
        resolve_member_type_ref(db, &kfim, khost, check_idx, &ref_u_null),
        Some(tp(db, check_u_owner, 0, Nullability::Unknown))
    );
    // Unresolved ref and non-method member return None.
    assert_eq!(
        resolve_kotlin_member_type_ref(db, &kfim, khost, check_idx, &ref_missing),
        None
    );
    assert_eq!(
        resolve_kotlin_member_type_ref(db, &kfim, khost, prop_idx, &ref_t_nn),
        None
    );
}
