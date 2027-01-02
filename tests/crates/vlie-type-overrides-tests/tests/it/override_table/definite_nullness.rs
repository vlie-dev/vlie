// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `definite_nullness_differs` tests across type shapes and deep flexible DAGs.

use super::*;

// ── Section 9: REGRESSION TEST 3 — `definite_nullness_differs` ───────────────

#[test]
fn definite_nullness_differs_on_direct_type_param_and_applied_args() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    db.add_java(
        "package j;\n\
         public interface JOne<A> {\n\
             void take(A x);\n\
         }\n\
         public interface JTwo<A, B> {\n\
             void takeFirst(A x);\n\
         }",
    );
    let bi_fn = ClassFileBuilder::build(
        &ClassSpec::new("java/util/function/BiFunction")
            .access(ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT)
            .sig("<T:Ljava/lang/Object;U:Ljava/lang/Object;R:Ljava/lang/Object;>Ljava/lang/Object;")
            .methods(&[MethodSpec::new(
                "apply",
                "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
            )
            .access(ACC_PUBLIC | ACC_ABSTRACT)
            .sig("(TT;TU;)TR;")]),
    );
    let map_cls = ClassFileBuilder::build(
        &ClassSpec::new("java/util/Map")
            .access(ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT)
            .sig("<K:Ljava/lang/Object;V:Ljava/lang/Object;>Ljava/lang/Object;")
            .methods(&[MethodSpec::new(
                "merge",
                "(Ljava/lang/Object;Ljava/lang/Object;Ljava/util/function/BiFunction;)Ljava/lang/Object;",
            )
            .sig("(TK;TV;Ljava/util/function/BiFunction<-TV;-TV;+TV;>;)TV;")]),
    );
    install_bytecode(
        &mut db,
        &[
            ("java/util/function/BiFunction", bi_fn),
            ("java/util/Map", map_cls),
        ],
    );
    let (_, kt_file) = db.add_kotlin(
        "import java.util.function.BiFunction\n\
         class DirectDiff<K, V> : java.util.Map<K, V> {\n\
             override fun merge(key: K, value: V, remappingFunction: BiFunction<in V & Any, in V & Any, out V?>): V? = null\n\
         }\n\
         class DirectSame<K, V> : java.util.Map<K, V> {\n\
             override fun merge(key: K, value: V & Any, remappingFunction: BiFunction<in V & Any, in V & Any, out V?>): V? = null\n\
         }\n\
         class DirectNonNullBound<K, V : Any> : java.util.Map<K, V> {\n\
             override fun merge(key: K, value: V, remappingFunction: BiFunction<in V, in V, out V?>): V? = null\n\
         }\n\
         class ArgDiff<K, V> : java.util.Map<K, V> {\n\
             override fun merge(key: K, value: V & Any, remappingFunction: BiFunction<in V, in V, out V?>): V? = null\n\
         }\n\
         class PlatformAllowsDefinite<T> : j.JOne<T> {\n\
             override fun take(x: T & Any) {}\n\
         }\n\
         class DifferentVar<A, B> : j.JTwo<A, B> {\n\
             fun takeFirst(x: B) {}\n\
         }",
    );
    db.seal_workspace();
    let db = db.db();

    let (_, _, direct_diff) = table_of(db, kt_file, "", "DirectDiff");
    assert!(
        overrides_for(&direct_diff, "merge").overridden.is_empty(),
        "unconstrained Kotlin V must NOT override enhanced Java V & Any"
    );
    assert!(!overrides_for(&direct_diff, "merge").uncertain);

    let (_, _, direct_same) = table_of(db, kt_file, "", "DirectSame");
    assert_eq!(overrides_for(&direct_same, "merge").overridden.len(), 1);

    let (_, _, direct_bound) = table_of(db, kt_file, "", "DirectNonNullBound");
    assert_eq!(
        overrides_for(&direct_bound, "merge").overridden.len(),
        1,
        "V : Any cannot hold null so V must match V & Any"
    );

    let (_, _, arg_diff) = table_of(db, kt_file, "", "ArgDiff");
    assert!(
        overrides_for(&arg_diff, "merge").overridden.is_empty(),
        "BiFunction<in V, ..> must NOT override BiFunction<in V & Any, ..>"
    );
    assert!(!overrides_for(&arg_diff, "merge").uncertain);

    let (_, _, platform_ok) = table_of(db, kt_file, "", "PlatformAllowsDefinite");
    assert_eq!(
        overrides_for(&platform_ok, "take").overridden.len(),
        1,
        "Java platform T! leaves definite nullness open so Kotlin T & Any must match"
    );

    let (_, _, diff_var) = table_of(db, kt_file, "", "DifferentVar");
    assert!(overrides_for(&diff_var, "takeFirst").overridden.is_empty());
    assert!(!overrides_for(&diff_var, "takeFirst").uncertain);
}

#[test]
fn definite_nullness_differs_inside_applied_outer_enclosing_type() {
    let (db, kt_file) = setup_java_and_kt(
        &["package j;\n\
           public interface JBase<A> {\n\
               void f(A x);\n\
           }"],
        "class Outer<X> {\n\
             inner class Inner\n\
         }\n\
         interface KOuterDnn<T> {\n\
             fun f(x: Outer<T & Any>.Inner)\n\
         }\n\
         interface KOuterPlain<T> {\n\
             fun f(x: Outer<T>.Inner)\n\
         }\n\
         class OuterDiff<T> : KOuterDnn<T> {\n\
             override fun f(x: Outer<T>.Inner) {}\n\
         }\n\
         class OuterSame<T> : KOuterDnn<T> {\n\
             override fun f(x: Outer<T & Any>.Inner) {}\n\
         }\n\
         class OuterNonNullBound<T : Any> : KOuterDnn<T> {\n\
             override fun f(x: Outer<T>.Inner) {}\n\
         }\n\
         class OuterPlatformMatch<T> : j.JBase<Outer<T>.Inner> {\n\
             override fun f(x: Outer<T & Any>.Inner) {}\n\
         }\n\
         class OuterSlotSplit<T> : KOuterDnn<T>, KOuterPlain<T>",
    );
    let db = db.db();

    let (_, _, diff) = table_of(db, kt_file, "", "OuterDiff");
    let inherited_f = diff
        .inherited
        .iter()
        .find(|m| m.name.as_str() == "f")
        .expect("inherited KOuterDnn.f");
    assert!(
        matches!(
            inherited_f.parameters[0].ty.map(|t| t.kind(db)),
            Some(TypeKind::Applied { outer: Some(_), .. })
        ),
        "test must exercise TypeKind::Applied with outer = Some(..)"
    );
    assert!(
        overrides_for(&diff, "f").overridden.is_empty(),
        "Outer<T>.Inner must NOT override Outer<T & Any>.Inner"
    );
    assert!(!overrides_for(&diff, "f").uncertain);

    let (_, _, same) = table_of(db, kt_file, "", "OuterSame");
    assert_eq!(overrides_for(&same, "f").overridden.len(), 1);

    let (_, _, non_null) = table_of(db, kt_file, "", "OuterNonNullBound");
    assert_eq!(overrides_for(&non_null, "f").overridden.len(), 1);

    let (_, _, plat) = table_of(db, kt_file, "", "OuterPlatformMatch");
    assert_eq!(overrides_for(&plat, "f").overridden.len(), 1);

    let (_, _, split) = table_of(db, kt_file, "", "OuterSlotSplit");
    let slots = slots_for(&split, "f");
    assert_eq!(
        slots.len(),
        2,
        "Outer<T & Any>.Inner and Outer<T>.Inner must not merge into one slot"
    );
    assert!(slots.iter().all(|s| !s.uncertain));
}

#[test]
fn definite_nullness_differs_inside_function_receiver_params_and_return() {
    let (db, kt_file) = setup_java_and_kt(
        &["package j;\n\
           public interface JBase<A> {\n\
               void f(A fn);\n\
           }"],
        "interface KFnRecv<T> { fun f(fn: (T & Any).() -> Unit) }\n\
         interface KFnParam<T> { fun f(fn: (Int, T & Any) -> Unit) }\n\
         interface KFnRet<T> { fun f(fn: () -> (T & Any)) }\n\
         class FnRecvDiff<T> : KFnRecv<T> {\n\
             override fun f(fn: T.() -> Unit) {}\n\
         }\n\
         class FnRecvSame<T> : KFnRecv<T> {\n\
             override fun f(fn: (T & Any).() -> Unit) {}\n\
         }\n\
         class FnRecvNonNull<T : Any> : KFnRecv<T> {\n\
             override fun f(fn: T.() -> Unit) {}\n\
         }\n\
         class FnRecvPlatform<T> : j.JBase<T.() -> Unit> {\n\
             override fun f(fn: (T & Any).() -> Unit) {}\n\
         }\n\
         class FnParamDiff<T> : KFnParam<T> {\n\
             override fun f(fn: (Int, T) -> Unit) {}\n\
         }\n\
         class FnParamSame<T> : KFnParam<T> {\n\
             override fun f(fn: (Int, T & Any) -> Unit) {}\n\
         }\n\
         class FnRetDiff<T> : KFnRet<T> {\n\
             override fun f(fn: () -> T) {}\n\
         }\n\
         class FnRetSame<T> : KFnRet<T> {\n\
             override fun f(fn: () -> (T & Any)) {}\n\
         }",
    );
    let db = db.db();

    // 1. Function receiver
    let (_, _, recv_diff) = table_of(db, kt_file, "", "FnRecvDiff");
    let recv_param = recv_diff
        .inherited
        .iter()
        .find(|m| m.name.as_str() == "f")
        .expect("KFnRecv.f")
        .parameters[0]
        .ty
        .expect("function param type");
    assert!(
        matches!(
            recv_param.kind(db),
            TypeKind::Function {
                receiver: Some(_),
                ..
            }
        ),
        "test must exercise TypeKind::Function with receiver = Some(..)"
    );
    assert!(
        overrides_for(&recv_diff, "f").overridden.is_empty(),
        "T.() -> Unit must NOT override (T & Any).() -> Unit"
    );
    assert!(!overrides_for(&recv_diff, "f").uncertain);

    let (_, _, recv_same) = table_of(db, kt_file, "", "FnRecvSame");
    assert_eq!(overrides_for(&recv_same, "f").overridden.len(), 1);

    let (_, _, recv_nn) = table_of(db, kt_file, "", "FnRecvNonNull");
    assert_eq!(overrides_for(&recv_nn, "f").overridden.len(), 1);

    let (_, _, recv_plat) = table_of(db, kt_file, "", "FnRecvPlatform");
    assert_eq!(overrides_for(&recv_plat, "f").overridden.len(), 1);

    // 2. Function value parameters
    let (_, _, param_diff) = table_of(db, kt_file, "", "FnParamDiff");
    let fn_param = param_diff
        .inherited
        .iter()
        .find(|m| m.name.as_str() == "f")
        .expect("KFnParam.f")
        .parameters[0]
        .ty
        .expect("function param type");
    assert!(
        matches!(fn_param.kind(db), TypeKind::Function { params, .. } if params.len() == 2),
        "test must exercise TypeKind::Function params"
    );
    assert!(
        overrides_for(&param_diff, "f").overridden.is_empty(),
        "(Int, T) -> Unit must NOT override (Int, T & Any) -> Unit"
    );
    assert!(!overrides_for(&param_diff, "f").uncertain);

    let (_, _, param_same) = table_of(db, kt_file, "", "FnParamSame");
    assert_eq!(overrides_for(&param_same, "f").overridden.len(), 1);

    // 3. Function return type
    let (_, _, ret_diff) = table_of(db, kt_file, "", "FnRetDiff");
    let fn_ret = ret_diff
        .inherited
        .iter()
        .find(|m| m.name.as_str() == "f")
        .expect("KFnRet.f")
        .parameters[0]
        .ty
        .expect("function param type");
    assert!(
        matches!(fn_ret.kind(db), TypeKind::Function { .. }),
        "test must exercise TypeKind::Function return type"
    );
    assert!(
        overrides_for(&ret_diff, "f").overridden.is_empty(),
        "() -> T must NOT override () -> (T & Any)"
    );
    assert!(!overrides_for(&ret_diff, "f").uncertain);

    let (_, _, ret_same) = table_of(db, kt_file, "", "FnRetSame");
    assert_eq!(overrides_for(&ret_same, "f").overridden.len(), 1);
}

#[test]
fn definite_nullness_differs_inside_flexible_type_both_directions() {
    let (db, kt_file) = setup_java_and_kt(
        &["package j;\n\
           public interface JArrBase<A> {\n\
               void f(A[] xs);\n\
           }"],
        "interface KArrDnn<T> {\n\
             fun f(xs: Array<T & Any>)\n\
         }\n\
         interface KArrPlain<T> {\n\
             fun f(xs: Array<T>)\n\
         }\n\
         class ArrDiff<T> : KArrDnn<T> {\n\
             override fun f(xs: Array<T>) {}\n\
         }\n\
         class ArrSame<T> : KArrDnn<T> {\n\
             override fun f(xs: Array<T & Any>) {}\n\
         }\n\
         class ArrNonNull<T : Any> : KArrDnn<T> {\n\
             override fun f(xs: Array<T>) {}\n\
         }\n\
         class FlexPlatformMatch<T> : j.JArrBase<T> {\n\
             override fun f(xs: Array<T & Any>) {}\n\
         }\n\
         class FlexSlotMerge<T> : j.JArrBase<T>, KArrDnn<T>\n\
         class ArrSlotSplit<T> : KArrDnn<T>, KArrPlain<T>",
    );
    let db = db.db();

    let (_, _, diff) = table_of(db, kt_file, "", "ArrDiff");
    assert!(
        overrides_for(&diff, "f").overridden.is_empty(),
        "Array<T> must NOT override Array<T & Any>"
    );
    assert!(!overrides_for(&diff, "f").uncertain);

    let (_, _, same) = table_of(db, kt_file, "", "ArrSame");
    assert_eq!(overrides_for(&same, "f").overridden.len(), 1);

    let (_, _, non_null) = table_of(db, kt_file, "", "ArrNonNull");
    assert_eq!(overrides_for(&non_null, "f").overridden.len(), 1);

    // Java `A[]` substituted with `T` produces `Flexible { lower: Array<T!>, upper: Array<out T!>? }`,
    // whose platform element `T!` accepts Kotlin `Array<T & Any>`.
    let (_, _, flex_match) = table_of(db, kt_file, "", "FlexPlatformMatch");
    let flex_param = flex_match
        .inherited
        .iter()
        .find(|m| m.name.as_str() == "f")
        .expect("JArrBase.f")
        .parameters[0]
        .ty
        .expect("flexible array param");
    assert!(
        matches!(flex_param.kind(db), TypeKind::Flexible { .. }),
        "Java A[] substituted with T must produce TypeKind::Flexible"
    );
    assert_eq!(overrides_for(&flex_match, "f").overridden.len(), 1);
    assert!(!overrides_for(&flex_match, "f").uncertain);

    // Comparing Flexible (Java A[]) on LHS against KArrDnn (Array<T & Any>) is never uncertain.
    let (_, _, flex_slot) = table_of(db, kt_file, "", "FlexSlotMerge");
    let flex_slots = slots_for(&flex_slot, "f");
    assert!(!flex_slots.is_empty());
    assert!(flex_slots.iter().all(|s| !s.uncertain));

    // Kotlin Array<T & Any> vs Array<T> must stay in two distinct slots.
    let (_, _, split) = table_of(db, kt_file, "", "ArrSlotSplit");
    let slots = slots_for(&split, "f");
    assert_eq!(slots.len(), 2);
    assert!(slots.iter().all(|s| !s.uncertain));
}

#[test]
fn definite_nullness_differs_on_deep_shared_flexible_dag_without_exponential_blowup() {
    // A 40-dimensional Java array `A[][][]...[]` lowers in Kotlin view to a 40-level
    // shared diamond DAG of `Flexible { lower: Array<prev>, upper: Array<out prev>? }`
    // (121 interned Type nodes, 2^40 paths without visited-pair deduplication).
    const DEEP: usize = 40;
    const SHALLOW_EXACT: usize = 24;
    let dims = |n: usize| "[]".repeat(n);
    let kt_arr = |n: usize, leaf: &str| format!("{}{leaf}{}", "Array<".repeat(n), ">".repeat(n));

    let java_src = format!(
        "package j;\n\
         public interface JDeep40<A> {{ void f(A{} xs); }}\n\
         public interface JDeep24<A> {{ void f(A{} xs); }}\n",
        dims(DEEP),
        dims(SHALLOW_EXACT),
    );
    let kt_src = format!(
        "interface KDeepDnn40<T> {{ fun f(xs: {}) }}\n\
         class KDeepDiff40<T> : KDeepDnn40<T> {{\n\
             override fun f(xs: {}) {{}}\n\
         }}\n\
         class DeepDiff40<T, U> : j.JDeep40<T> {{\n\
             override fun f(xs: {}) {{}}\n\
         }}\n\
         class DeepNoDiff40<T> : j.JDeep40<T> {{\n\
             override fun f(xs: {}) {{}}\n\
         }}\n\
         class DeepDiff24<T, U> : j.JDeep24<T> {{\n\
             override fun f(xs: {}) {{}}\n\
         }}\n\
         class DeepSame24<T> : j.JDeep24<T> {{\n\
             override fun f(xs: {}) {{}}\n\
         }}\n",
        kt_arr(DEEP, "T & Any"),
        kt_arr(DEEP, "T"),
        kt_arr(DEEP, "U & Any"),
        kt_arr(DEEP, "T & Any"),
        kt_arr(SHALLOW_EXACT, "U & Any"),
        kt_arr(SHALLOW_EXACT, "T & Any"),
    );

    let (db, kt_file) = setup_java_and_kt(&[&java_src], &kt_src);
    let db = db.db();

    // Verify the inherited Java parameter forms a genuine 40-level shared diamond Flexible DAG.
    let (_, _, diff40) = table_of(db, kt_file, "", "DeepDiff40");
    let mut cur = diff40
        .inherited
        .iter()
        .find(|m| m.name.as_str() == "f")
        .expect("JDeep40.f")
        .parameters[0]
        .ty
        .expect("40-level flexible param");
    for level in 0..DEEP {
        let TypeKind::Flexible { lower, upper } = cur.kind(db) else {
            panic!(
                "expected TypeKind::Flexible at level {level}, got {:?}",
                cur.kind(db)
            );
        };
        let (TypeKind::Applied { args: lo_args, .. }, TypeKind::Applied { args: hi_args, .. }) =
            (lower.kind(db), upper.kind(db))
        else {
            panic!("expected Flexible bounds to wrap Array at level {level}");
        };
        let lo_inner = lo_args[0].inner().expect("lower element");
        let hi_inner = hi_args[0].inner().expect("upper element");
        assert_eq!(
            lo_inner, hi_inner,
            "level {level} must share the same inner Flexible node"
        );
        cur = lo_inner;
    }
    assert!(matches!(cur.kind(db), TypeKind::TypeParam { .. }));

    // 40-level diamond DAG WITH leaf difference (`T!` vs `U & Any`):
    // `definite_nullness_differs` walks the shared DAG linearly and returns `true`.
    assert!(
        overrides_for(&diff40, "f").overridden.is_empty(),
        "40-level Flexible(T!) must NOT match Array^40<U & Any>"
    );
    assert!(!overrides_for(&diff40, "f").uncertain);

    // 40-level Kotlin `T` vs `T & Any` leaf difference completes immediately and rejects match.
    let (_, _, kdiff40) = table_of(db, kt_file, "", "KDeepDiff40");
    assert!(
        overrides_for(&kdiff40, "f").overridden.is_empty(),
        "Array^40<T> must NOT match Array^40<T & Any>"
    );
    assert!(!overrides_for(&kdiff40, "f").uncertain);

    // 40-level diamond DAG WITHOUT leaf difference (`T!` vs `T & Any`):
    // `definite_nullness_differs` explores the entire 40-level diamond DAG without
    // exponential blowup and completes immediately.
    let (_, _, no_diff40) = table_of(db, kt_file, "", "DeepNoDiff40");
    assert!(no_diff40.complete);
    let _ = overrides_for(&no_diff40, "f");

    // 24-level diamond DAG (2^24 paths without memoization, within SubtypeChecker depth cap):
    // verifies both the mismatch and the full override match end-to-end.
    let (_, _, diff24) = table_of(db, kt_file, "", "DeepDiff24");
    assert!(overrides_for(&diff24, "f").overridden.is_empty());
    assert!(!overrides_for(&diff24, "f").uncertain);

    let (_, _, same24) = table_of(db, kt_file, "", "DeepSame24");
    assert_eq!(overrides_for(&same24, "f").overridden.len(), 1);
    assert!(!overrides_for(&same24, "f").uncertain);
}
