// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

// ============================================================================
// parameter_erasure, parameter_erasure_name, erased_parameter_names*, same_parameter_erasures
// ============================================================================

#[test]
fn parameter_erasure_and_name_cover_primitives_classes_arrays_vars_intersections_captures_and_errors()
 {
    let (tdb, file) = java_workspace(
        "package p;\n\
         import java.util.List;\n\
         interface I1 {}\n\
         interface I2 {}\n\
         class Outer<T> { class Inner<U> {} }\n\
         class Host<\n\
             Unbounded,\n\
             NumBound extends Number,\n\
             InterBound extends Number & I1 & I2,\n\
             SiblingBound extends NumBound,\n\
             CycA extends CycB,\n\
             CycB extends CycA\n\
         > {}\n",
    );
    let db = tdb.db();
    let view = view_of(db, file);

    let obj_id = class_id(db, view, "java.lang", "Object");
    let num_id = class_id(db, view, "java.lang", "Number");
    let str_id = class_id(db, view, "java.lang", "String");
    let list_id = class_id(db, view, "java.util", "List");
    let i1_id = class_id(db, view, "p", "I1");
    let outer_id = class_id(db, view, "p", "Outer");
    let inner_id = nested_id(db, view, outer_id, "Inner");
    let host_id = class_id(db, view, "p", "Host");

    // All 8 JVM primitives erase to themselves and format as variant debug names.
    for (prim, expected_name) in [
        (PrimitiveType::Boolean, "Boolean"),
        (PrimitiveType::Byte, "Byte"),
        (PrimitiveType::Short, "Short"),
        (PrimitiveType::Int, "Int"),
        (PrimitiveType::Long, "Long"),
        (PrimitiveType::Float, "Float"),
        (PrimitiveType::Double, "Double"),
        (PrimitiveType::Char, "Char"),
    ] {
        let pty = Type::new_primitive(db, prim);
        assert_eq!(parameter_erasure(db, view, pty), Some(pty));
        assert_eq!(
            parameter_erasure_name(db, view, pty),
            Some(expected_name.to_owned())
        );
    }

    // Parameterized class -> raw class; nested inner class -> canonical dotted name.
    let list_str = applied(
        db,
        list_id,
        &[TypeArg::Invariant(bare(db, str_id))],
        None,
        Nullability::Unknown,
    );
    assert_eq!(
        parameter_erasure(db, view, list_str),
        Some(unknown_bare(db, list_id))
    );
    assert_eq!(
        parameter_erasure_name(db, view, list_str),
        Some("java.util.List".to_owned())
    );

    let outer_str = applied(
        db,
        outer_id,
        &[TypeArg::Invariant(bare(db, str_id))],
        None,
        Nullability::NotNull,
    );
    let inner_ty = applied(
        db,
        inner_id,
        &[TypeArg::Invariant(bare(db, num_id))],
        Some(outer_str),
        Nullability::NotNull,
    );
    assert_eq!(
        parameter_erasure_name(db, view, inner_ty),
        Some("p.Outer.Inner".to_owned())
    );

    // Arrays and nested arrays preserve outer-to-inner nullability and append "[]".
    let nested_arr = arr(
        db,
        arr(db, list_str, Nullability::Nullable),
        Nullability::NotNull,
    );
    let erased_arr = parameter_erasure(db, view, nested_arr).expect("erased 2D array");
    assert_eq!(
        erased_arr,
        arr(
            db,
            arr(db, unknown_bare(db, list_id), Nullability::Nullable),
            Nullability::NotNull
        )
    );
    assert_eq!(
        parameter_erasure_name(db, view, nested_arr),
        Some("java.util.List[][]".to_owned())
    );
    assert_eq!(
        parameter_erasure_name(
            db,
            view,
            arr(
                db,
                Type::new_primitive(db, PrimitiveType::Int),
                Nullability::NotNull
            )
        ),
        Some("Int[]".to_owned())
    );

    // Type parameters: unbounded -> java.lang.Object, bounded -> leftmost bound, cyclic -> None.
    let unbounded = tp(db, host_id, 0, Nullability::Unknown);
    let num_bound = tp(db, host_id, 1, Nullability::Unknown);
    let inter_bound = tp(db, host_id, 2, Nullability::Unknown);
    let sibling_bound = tp(db, host_id, 3, Nullability::Unknown);
    let cyc_a = tp(db, host_id, 4, Nullability::Unknown);

    assert_eq!(
        parameter_erasure(db, view, unbounded),
        Some(unknown_bare(db, obj_id))
    );
    assert_eq!(
        parameter_erasure_name(db, view, unbounded),
        Some("java.lang.Object".to_owned())
    );
    assert_eq!(
        parameter_erasure(db, view, num_bound),
        Some(unknown_bare(db, num_id))
    );
    assert_eq!(
        parameter_erasure_name(db, view, inter_bound),
        Some("java.lang.Number".to_owned())
    );
    assert_eq!(
        parameter_erasure_name(db, view, sibling_bound),
        Some("java.lang.Number".to_owned())
    );
    assert_eq!(parameter_erasure(db, view, cyc_a), None);

    // Intersection erases to its leftmost component.
    let inter = Type::new(
        db,
        TypeKind::Intersection(Box::new([bare(db, i1_id), bare(db, num_id)])),
        Nullability::NotNull,
    );
    assert_eq!(
        parameter_erasure_name(db, view, inter),
        Some("p.I1".to_owned())
    );

    // Flexible type erases through lower bound.
    let flex = Type::new(
        db,
        TypeKind::Flexible {
            lower: bare(db, str_id),
            upper: applied(db, str_id, &[], None, Nullability::Nullable),
        },
        Nullability::NotNull,
    );
    assert_eq!(
        parameter_erasure_name(db, view, flex),
        Some("java.lang.String".to_owned())
    );

    // Captured type erases through its upper bound.
    let cap = Type::capture_group(
        db,
        list_id,
        CaptureSite::Expression(1),
        &[CaptureBounds {
            index: 0,
            upper: list_str,
            lower: None,
        }],
        Nullability::NotNull,
    )[0];
    assert_eq!(
        parameter_erasure_name(db, view, cap),
        Some("java.util.List".to_owned())
    );

    // Function types erase to their Kotlin `FunctionN` class.
    let fn1 = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([bare(db, str_id)]),
            ret: bare(db, str_id),
            suspend: false,
        },
        Nullability::NotNull,
    );
    let fn1_id = kotlin_builtin_type_id_in_view(db, view, "Function1").expect("kotlin.Function1");
    assert_eq!(parameter_erasure(db, view, fn1), Some(bare(db, fn1_id)));
    assert_eq!(
        parameter_erasure_name(db, view, fn1),
        Some("kotlin.jvm.functions.Function1".to_owned())
    );

    // Non-erasable kinds return None.
    let non_erasable = [
        Type::new_error(db),
        Type::new_unit(db),
        Type::new_never(db, Nullability::NotNull),
        Type::new(
            db,
            TypeKind::InferVar {
                id: InferVarId::new(1),
                flavour: InferVarFlavour::Invocation,
            },
            Nullability::NotNull,
        ),
        Type::new(
            db,
            TypeKind::IntegerLiteral(IntegerConstant {
                value: Some(7),
                unsigned: false,
            }),
            Nullability::NotNull,
        ),
    ];
    for ty in non_erasable {
        assert_eq!(parameter_erasure(db, view, ty), None, "{ty:?}");
        assert_eq!(parameter_erasure_name(db, view, ty), None, "{ty:?}");
    }
}

#[test]
fn parameter_erasure_name_maps_kotlin_primitives_arrays_collections_and_nothing_on_jvm() {
    let (tdb, kt_file) = kotlin_workspace("package k\nclass Anchor\n");
    let db = tdb.db();
    let view = view_of(db, kt_file);

    let k_int = builtin(db, view, "Int");
    let k_int_null = k_int.or_null(db);
    let k_int_unknown = k_int.with_top_nullability(db, Nullability::Unknown);
    let k_int_arr = builtin(db, view, "IntArray");
    let k_int_arr_null = k_int_arr.or_null(db);
    let k_bool = builtin(db, view, "Boolean");
    let k_bool_null = k_bool.or_null(db);
    let k_string = builtin(db, view, "String");
    let k_any = builtin(db, view, "Any");
    let k_nothing = builtin(db, view, "Nothing");
    let k_list = kotlin_class(db, view, "List", Box::new([TypeArg::Invariant(k_string)]))
        .expect("kotlin.collections.List");
    let k_mut_map = kotlin_class(
        db,
        view,
        "MutableMap",
        Box::new([TypeArg::Invariant(k_string), TypeArg::Invariant(k_int)]),
    )
    .expect("kotlin.collections.MutableMap");

    assert_eq!(
        parameter_erasure_name(db, view, k_int),
        Some("Int".to_owned())
    );
    assert_eq!(
        parameter_erasure_name(db, view, k_int_null),
        Some("java.lang.Integer".to_owned())
    );
    assert_eq!(
        parameter_erasure_name(db, view, k_int_unknown),
        Some("java.lang.Integer".to_owned())
    );
    assert_eq!(
        parameter_erasure_name(db, view, k_int_arr),
        Some("Int[]".to_owned())
    );
    assert_eq!(
        parameter_erasure_name(db, view, k_int_arr_null),
        Some("Int[]".to_owned())
    );
    assert_eq!(
        parameter_erasure_name(db, view, k_bool),
        Some("Boolean".to_owned())
    );
    assert_eq!(
        parameter_erasure_name(db, view, k_bool_null),
        Some("java.lang.Boolean".to_owned())
    );
    assert_eq!(
        parameter_erasure_name(db, view, k_string),
        Some("java.lang.String".to_owned())
    );
    assert_eq!(
        parameter_erasure_name(db, view, k_any),
        Some("java.lang.Object".to_owned())
    );
    assert_eq!(
        parameter_erasure_name(db, view, k_list),
        Some("java.util.List".to_owned())
    );
    assert_eq!(
        parameter_erasure_name(db, view, k_mut_map),
        Some("java.util.Map".to_owned())
    );
    assert_eq!(
        parameter_erasure_name(db, view, k_nothing),
        Some("kotlin.Nothing".to_owned())
    );
}

#[test]
fn erased_parameter_names_and_given_cover_java_generics_raw_shadowing_and_kotlin_functions() {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_STD_STUBS);
    tdb.add_java(JAVA_UTIL_STUBS);
    let (_, java_file) = tdb.add_java(
        "package p;\n\
         import java.util.List;\n\
         class Base<T extends Number, U> {\n\
             void take(T a, U[] b, List<U> c, int d) {}\n\
             <T extends CharSequence, W> void shadow(T a, W b, U c) {}\n\
         }\n\
         class Sub extends Base<Integer, String> {}\n\
         class RawSub extends Base {}\n\
         class Unrelated {}\n",
    );
    let (_, kt_file) = tdb.add_kotlin(
        "package k\n\
         typealias StrAlias = String\n\
         typealias IntAlias = Int\n\
         class KHost<T : Any> {\n\
             fun fns(\n\
                 f0: () -> Unit,\n\
                 f2: (Int, String) -> Boolean,\n\
                 ext: String.(Int) -> Unit,\n\
                 sus: suspend (Int) -> String,\n\
                 a: Int,\n\
                 b: Int?,\n\
                 c: IntArray,\n\
                 d: StrAlias,\n\
                 e: IntAlias?,\n\
                 g: T,\n\
                 h: T?\n\
             ) {}\n\
         }\n\
         class KSub : KHost<Int>()\n",
    );
    tdb.seal_workspace();
    let db = tdb.db();
    let jview = view_of(db, java_file);
    let kview = view_of(db, kt_file);

    let base = class_id(db, jview, "p", "Base");
    let sub = class_id(db, jview, "p", "Sub");
    let raw_sub = class_id(db, jview, "p", "RawSub");
    let unrelated = class_id(db, jview, "p", "Unrelated");
    let take_idx = member_index(db, jview, base, "take");
    let shadow_idx = member_index(db, jview, base, "shadow");

    // Parameterized subclass substitutes T -> Integer, U[] -> String[].
    let sub_names = erased_parameter_names(db, jview, sub, base, take_idx).expect("Sub.take");
    assert_eq!(
        sub_names.as_ref(),
        &[
            "java.lang.Integer",
            "java.lang.String[]",
            "java.util.List",
            "Int"
        ]
    );

    // Raw subclass erases T -> Number, U -> Object.
    let raw_names = erased_parameter_names(db, jview, raw_sub, base, take_idx).expect("Raw.take");
    assert_eq!(
        raw_names.as_ref(),
        &[
            "java.lang.Number",
            "java.lang.Object[]",
            "java.util.List",
            "Int"
        ]
    );

    // Method type variable T shadows class type variable T!
    let shadow_names =
        erased_parameter_names(db, jview, sub, base, shadow_idx).expect("Sub.shadow");
    assert_eq!(
        shadow_names.as_ref(),
        &[
            "java.lang.CharSequence",
            "java.lang.Object",
            "java.lang.String"
        ]
    );

    // Unrelated class returns None.
    assert_eq!(
        erased_parameter_names(db, jview, unrelated, base, take_idx),
        None
    );

    // erased_parameter_names_given with explicit args, None (raw), and too-short slice.
    let long_ty = bare(db, class_id(db, jview, "java.lang", "Long"));
    let str_ty = bare(db, class_id(db, jview, "java.lang", "String"));
    let given_param =
        erased_parameter_names_given(db, jview, base, take_idx, Some(&[long_ty, str_ty]))
            .expect("given explicit");
    assert_eq!(
        given_param.as_ref(),
        &[
            "java.lang.Long",
            "java.lang.String[]",
            "java.util.List",
            "Int"
        ]
    );
    let given_raw = erased_parameter_names_given(db, jview, base, take_idx, None).expect("raw");
    assert_eq!(given_raw, raw_names);
    assert_eq!(
        erased_parameter_names_given(db, jview, base, take_idx, Some(&[long_ty])),
        None
    );

    // Kotlin function types, primitives, nullable primitives, primitive arrays, and typealiases.
    let khost = class_id(db, kview, "k", "KHost");
    let ksub = class_id(db, kview, "k", "KSub");
    let fns_idx = member_index(db, kview, khost, "fns");
    let kt_names = erased_parameter_names(db, kview, ksub, khost, fns_idx).expect("KSub.fns");
    assert_eq!(
        kt_names.as_ref(),
        &[
            "kotlin.jvm.functions.Function0",
            "kotlin.jvm.functions.Function2",
            "kotlin.jvm.functions.Function2",
            "kotlin.jvm.functions.Function2",
            "Int",
            "java.lang.Integer",
            "Int[]",
            "java.lang.String",
            "java.lang.Integer",
            "Int",
            "java.lang.Integer",
        ]
    );
}

#[test]
fn same_parameter_erasures_distinguishes_erased_matches_and_mismatches() {
    let (tdb, file) = java_workspace(
        "package p;\n\
         import java.util.List;\n\
         import java.util.Set;\n\
         class Host {\n\
             void listStr(List<String> a) {}\n\
             void listInt(List<Integer> a) {}\n\
             void setStr(Set<String> a) {}\n\
             <T> void genUnbounded(T a) {}\n\
             void obj(Object a) {}\n\
             <T extends Number> void genNum(T a) {}\n\
             void num(Number a) {}\n\
             void primInt(int a) {}\n\
             void primLong(long a) {}\n\
             void boxedInt(Integer a) {}\n\
             void two(Object a, Object b) {}\n\
             void err(Missing a) {}\n\
         }\n",
    );
    let db = tdb.db();
    let fim = fim_of(db, file);
    let view = view_of(db, file);
    let host = class_id(db, view, "p", "Host");

    let mp = |name: &str| {
        let idx = member_index(db, view, host, name);
        member_parameters(db, &fim, host, host, idx).expect(name)
    };

    let list_str = mp("listStr");
    let list_int = mp("listInt");
    let set_str = mp("setStr");
    let gen_unbounded = mp("genUnbounded");
    let obj = mp("obj");
    let gen_num = mp("genNum");
    let num = mp("num");
    let prim_int = mp("primInt");
    let prim_long = mp("primLong");
    let boxed_int = mp("boxedInt");
    let two = mp("two");
    let err = clash_parameters(db, &fim, host, host, member_index(db, view, host, "err"))
        .expect("clash err");

    assert!(same_parameter_erasures(db, &list_str, &list_int));
    assert!(same_parameter_erasures(db, &gen_unbounded, &obj));
    assert!(same_parameter_erasures(db, &gen_num, &num));
    assert!(!same_parameter_erasures(db, &list_str, &set_str));
    assert!(!same_parameter_erasures(db, &prim_int, &prim_long));
    assert!(!same_parameter_erasures(db, &prim_int, &boxed_int));
    assert!(!same_parameter_erasures(db, &obj, &two));
    assert!(!same_parameter_erasures(db, &err, &obj));
    assert!(!same_parameter_erasures(db, &err, &err));
}

/// Sibling regression test for `TypeParam` erasure via leftmost
/// `declared_bounds_as_written`:
/// (a) cross-owner method type parameter bound (`Outer<A extends Number>` /
///     `<B extends A>`) and chained sibling bounds (`<T extends U, U extends
///     CharSequence & Comparable<U>>`);
/// (b) leftmost vs non-leftmost intersection bounds (`Serializable & Number` vs
///     `Number & Serializable`) and unbounded `<T>` -> `java.lang.Object`.
#[test]
fn parameter_erasure_leftmost_declared_bounds_and_cross_owner_type_params() {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_STD_STUBS);
    tdb.add_java(JAVA_UTIL_STUBS);
    tdb.add_java("package java.io;\npublic interface Serializable {}\n");
    let (_, file) = tdb.add_java(
        "package p;\n\
         import java.io.Serializable;\n\
         class Outer<A extends Number> {\n\
             <B extends A> void f(B b) {}\n\
         }\n\
         class Chained<T extends U, U extends CharSequence & Comparable<U>> {\n\
             void g(T t, U u) {}\n\
         }\n\
         class Leftmost<\n\
             SerFirst extends Serializable & Number,\n\
             NumFirst extends Number & Serializable,\n\
             SerChar extends Serializable & CharSequence,\n\
             CharSer extends CharSequence & Serializable,\n\
             Unbounded\n\
         > {\n\
             void h(SerFirst a, NumFirst b, SerChar c, CharSer d, Unbounded e) {}\n\
         }\n",
    );
    tdb.seal_workspace();
    let db = tdb.db();
    let view = view_of(db, file);

    let obj_id = class_id(db, view, "java.lang", "Object");
    let num_id = class_id(db, view, "java.lang", "Number");
    let cs_id = class_id(db, view, "java.lang", "CharSequence");
    let ser_id = class_id(db, view, "java.io", "Serializable");

    // (a) Cross-owner bound: method type param `B` bounded by class type param `A extends Number`.
    let outer = class_id(db, view, "p", "Outer");
    let f_idx = member_index(db, view, outer, "f");
    let f_owner =
        method_type_param_owner(db, file, outer, f_idx).expect("Outer.f type param owner");
    let b_tp = tp(db, f_owner, 0, Nullability::Unknown);
    assert_eq!(
        parameter_erasure(db, view, b_tp),
        Some(unknown_bare(db, num_id))
    );
    assert_eq!(
        parameter_erasure_name(db, view, b_tp),
        Some("java.lang.Number".to_owned())
    );
    assert_eq!(
        erased_parameter_names(db, view, outer, outer, f_idx).as_deref(),
        Some(["java.lang.Number".to_owned()].as_slice())
    );

    // Chained sibling bound: `T extends U`, `U extends CharSequence & Comparable<U>`.
    let chained = class_id(db, view, "p", "Chained");
    let g_idx = member_index(db, view, chained, "g");
    let t_tp = tp(db, chained, 0, Nullability::Unknown);
    let u_tp = tp(db, chained, 1, Nullability::Unknown);
    assert_eq!(
        parameter_erasure(db, view, t_tp),
        Some(unknown_bare(db, cs_id))
    );
    assert_eq!(
        parameter_erasure_name(db, view, t_tp),
        Some("java.lang.CharSequence".to_owned())
    );
    assert_eq!(
        parameter_erasure(db, view, u_tp),
        Some(unknown_bare(db, cs_id))
    );
    assert_eq!(
        erased_parameter_names(db, view, chained, chained, g_idx).as_deref(),
        Some(
            [
                "java.lang.CharSequence".to_owned(),
                "java.lang.CharSequence".to_owned(),
            ]
            .as_slice()
        )
    );

    // (b) Leftmost bound vs non-leftmost bound and unbounded fallback.
    let leftmost = class_id(db, view, "p", "Leftmost");
    let h_idx = member_index(db, view, leftmost, "h");
    let ser_first = tp(db, leftmost, 0, Nullability::Unknown);
    let num_first = tp(db, leftmost, 1, Nullability::Unknown);
    let ser_char = tp(db, leftmost, 2, Nullability::Unknown);
    let char_ser = tp(db, leftmost, 3, Nullability::Unknown);
    let unbounded = tp(db, leftmost, 4, Nullability::Unknown);

    assert_eq!(
        parameter_erasure(db, view, ser_first),
        Some(unknown_bare(db, ser_id))
    );
    assert_eq!(
        parameter_erasure_name(db, view, ser_first),
        Some("java.io.Serializable".to_owned())
    );
    assert_eq!(
        parameter_erasure(db, view, num_first),
        Some(unknown_bare(db, num_id))
    );
    assert_eq!(
        parameter_erasure_name(db, view, num_first),
        Some("java.lang.Number".to_owned())
    );
    assert_eq!(
        parameter_erasure(db, view, ser_char),
        Some(unknown_bare(db, ser_id))
    );
    assert_eq!(
        parameter_erasure(db, view, char_ser),
        Some(unknown_bare(db, cs_id))
    );
    assert_eq!(
        parameter_erasure(db, view, unbounded),
        Some(unknown_bare(db, obj_id))
    );
    assert_eq!(
        parameter_erasure_name(db, view, unbounded),
        Some("java.lang.Object".to_owned())
    );
    assert_eq!(
        erased_parameter_names(db, view, leftmost, leftmost, h_idx).as_deref(),
        Some(
            [
                "java.io.Serializable".to_owned(),
                "java.lang.Number".to_owned(),
                "java.io.Serializable".to_owned(),
                "java.lang.CharSequence".to_owned(),
                "java.lang.Object".to_owned(),
            ]
            .as_slice()
        )
    );
}

#[test]
fn parameter_erasure_kotlin_function_bounds_and_unbounded_without_jdk() {
    // Stdlib-less, JDK-less Kotlin workspace: no `java.lang.Object` on classpath.
    let mut tdb = TestDb::new();
    let (_, kt_file) = tdb.add_kotlin(
        "package k\n\
         class Runner {\n\
             fun <F : () -> Unit> run(f: F) {}\n\
             fun <F : String.(Int) -> Boolean> run2(f: F) {}\n\
             fun <F : suspend () -> Unit> runSuspend(f: F) {}\n\
             fun <T> unboundedMethod(x: T) {}\n\
         }\n\
         class Box<T> {\n\
             fun take(x: T) {}\n\
         }\n",
    );
    tdb.seal_workspace();
    let db = tdb.db();
    let view = view_of(db, kt_file);

    assert!(
        resolve_type_id_in_view(db, view, "java.lang", "Object").is_none(),
        "fixture must have no java.lang.Object on classpath"
    );

    let runner = class_id(db, view, "k", "Runner");
    let fn0_id = kotlin_builtin_type_id_in_view(db, view, "Function0").expect("kotlin.Function0");
    let fn2_id = kotlin_builtin_type_id_in_view(db, view, "Function2").expect("kotlin.Function2");
    let any_id = kotlin_builtin_type_id_in_view(db, view, "Any").expect("kotlin.Any");

    // (a) Kotlin type parameters bounded by function types erase cleanly and
    // consistently across `parameter_erasure_name` and `erased_parameter_names`.
    let run_idx = member_index(db, view, runner, "run");
    let run_owner = method_type_param_owner(db, kt_file, runner, run_idx).expect("Runner.run");
    let f0_tp = tp(db, run_owner, 0, Nullability::NotNull);
    assert_eq!(parameter_erasure(db, view, f0_tp), Some(bare(db, fn0_id)));
    assert_eq!(
        parameter_erasure_name(db, view, f0_tp),
        Some("kotlin.jvm.functions.Function0".to_owned())
    );
    assert_eq!(
        erased_parameter_names(db, view, runner, runner, run_idx).as_deref(),
        Some(["kotlin.jvm.functions.Function0".to_owned()].as_slice())
    );

    let run2_idx = member_index(db, view, runner, "run2");
    let run2_owner = method_type_param_owner(db, kt_file, runner, run2_idx).expect("Runner.run2");
    let f2_tp = tp(db, run2_owner, 0, Nullability::NotNull);
    assert_eq!(parameter_erasure(db, view, f2_tp), Some(bare(db, fn2_id)));
    assert_eq!(
        parameter_erasure_name(db, view, f2_tp),
        Some("kotlin.jvm.functions.Function2".to_owned())
    );
    assert_eq!(
        erased_parameter_names(db, view, runner, runner, run2_idx).as_deref(),
        Some(["kotlin.jvm.functions.Function2".to_owned()].as_slice())
    );

    let susp_idx = member_index(db, view, runner, "runSuspend");
    let susp_owner =
        method_type_param_owner(db, kt_file, runner, susp_idx).expect("Runner.runSuspend");
    let fsusp_tp = tp(db, susp_owner, 0, Nullability::NotNull);
    assert_eq!(
        parameter_erasure_name(db, view, fsusp_tp),
        Some("kotlin.jvm.functions.Function1".to_owned())
    );
    assert_eq!(
        erased_parameter_names(db, view, runner, runner, susp_idx).as_deref(),
        Some(["kotlin.jvm.functions.Function1".to_owned()].as_slice())
    );

    // (b) Unbounded Kotlin `<T>` without `java.lang.Object` falls back to `kotlin.Any`
    // (which formats as `java.lang.Object` on JVM) instead of returning `None`.
    let box_cls = class_id(db, view, "k", "Box");
    let box_t = tp(db, box_cls, 0, Nullability::NotNull);
    let take_idx = member_index(db, view, box_cls, "take");
    assert_eq!(parameter_erasure(db, view, box_t), Some(bare(db, any_id)));
    assert_eq!(
        parameter_erasure_name(db, view, box_t),
        Some("java.lang.Object".to_owned())
    );
    assert_eq!(
        erased_parameter_names(db, view, box_cls, box_cls, take_idx).as_deref(),
        Some(["java.lang.Object".to_owned()].as_slice())
    );

    let unb_idx = member_index(db, view, runner, "unboundedMethod");
    let unb_owner =
        method_type_param_owner(db, kt_file, runner, unb_idx).expect("Runner.unboundedMethod");
    let unb_t = tp(db, unb_owner, 0, Nullability::NotNull);
    assert_eq!(parameter_erasure(db, view, unb_t), Some(bare(db, any_id)));
    assert_eq!(
        parameter_erasure_name(db, view, unb_t),
        Some("java.lang.Object".to_owned())
    );
    assert_eq!(
        erased_parameter_names(db, view, runner, runner, unb_idx).as_deref(),
        Some(["java.lang.Object".to_owned()].as_slice())
    );
}
