// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_mocks::classpath::{
    ClassFileBuilder, ClassSpec, MethodSpec, install_memory_classpath,
};

use super::*;

// ============================================================================
// member_parameters, member_parameters_in_view, clash_parameters, subsignature
// ============================================================================

#[test]
fn member_parameters_basic_java_primitives_arrays_varargs_and_constructors() {
    let (tdb, file) = java_workspace(
        "package p;\n\
         class Base {\n\
             int field;\n\
             Base(int n, String... tags) {}\n\
             void m(boolean b, int[] nums, String[][] grid, long... tail) {}\n\
         }\n\
         class Other {}\n",
    );
    let db = tdb.db();
    let fim = fim_of(db, file);
    let view = view_of(db, file);
    let base = class_id(db, view, "p", "Base");
    let other = class_id(db, view, "p", "Other");

    let m_idx = member_index(db, view, base, "m");
    let f_idx = member_index(db, view, base, "field");
    let c_idx = ctor_indices(db, view, base)[0];

    let mp = member_parameters(db, &fim, base, base, m_idx).expect("m params");
    assert_eq!(mp.types.len(), 4);
    assert!(mp.varargs);
    assert!(!mp.is_generic());
    assert!(mp.method_owner.is_none());
    assert_eq!(mp.types[0], Type::new_primitive(db, PrimitiveType::Boolean));
    assert_eq!(
        mp.types[1],
        arr(
            db,
            Type::new_primitive(db, PrimitiveType::Int),
            Nullability::Unknown
        )
    );
    let string_ty = unknown_bare(db, class_id(db, view, "java.lang", "String"));
    assert_eq!(
        mp.types[2],
        arr(
            db,
            arr(db, string_ty, Nullability::Unknown),
            Nullability::Unknown
        )
    );
    assert_eq!(
        mp.types[3],
        arr(
            db,
            Type::new_primitive(db, PrimitiveType::Long),
            Nullability::Unknown
        )
    );

    // Same result through member_parameters_in_view.
    assert_eq!(
        member_parameters_in_view(db, view, base, base, m_idx),
        Some(mp)
    );

    // Constructor parameters.
    let cp = member_parameters(db, &fim, base, base, c_idx).expect("ctor params");
    assert_eq!(cp.types.len(), 2);
    assert!(cp.varargs);
    assert_eq!(cp.types[0], Type::new_primitive(db, PrimitiveType::Int));
    assert_eq!(cp.types[1], arr(db, string_ty, Nullability::Unknown));

    // Field, out-of-bounds, and unrelated class return None.
    assert_eq!(member_parameters(db, &fim, base, base, f_idx), None);
    assert_eq!(member_parameters(db, &fim, base, base, 99), None);
    assert_eq!(member_parameters(db, &fim, other, base, m_idx), None);
}

#[test]
fn member_parameters_generic_substitution_and_raw_erasure_in_subclasses() {
    let (tdb, file) = java_workspace(
        "package p;\n\
         import java.util.List;\n\
         class Base<T extends Number, U> {\n\
             void accept(T first, List<U> second) {}\n\
             <M extends Number> void gen(T a, M b) {}\n\
         }\n\
         class Sub extends Base<Integer, String> {}\n\
         class Forward<X extends Number> extends Base<X, Long> {}\n\
         class RawSub extends Base {}\n",
    );
    let db = tdb.db();
    let fim = fim_of(db, file);
    let view = view_of(db, file);

    let base = class_id(db, view, "p", "Base");
    let sub = class_id(db, view, "p", "Sub");
    let forward = class_id(db, view, "p", "Forward");
    let raw_sub = class_id(db, view, "p", "RawSub");
    let list_id = class_id(db, view, "java.util", "List");
    let number_ty = unknown_bare(db, class_id(db, view, "java.lang", "Number"));
    let integer_ty = unknown_bare(db, class_id(db, view, "java.lang", "Integer"));
    let string_ty = unknown_bare(db, class_id(db, view, "java.lang", "String"));
    let long_ty = unknown_bare(db, class_id(db, view, "java.lang", "Long"));

    let accept_idx = member_index(db, view, base, "accept");
    let gen_idx = member_index(db, view, base, "gen");

    // Parameterized concrete subclass: T -> Integer, List<U> -> List<String>.
    let sub_accept = member_parameters(db, &fim, sub, base, accept_idx).expect("Sub.accept");
    assert_eq!(sub_accept.types[0], integer_ty);
    assert_eq!(
        sub_accept.types[1],
        applied(
            db,
            list_id,
            &[TypeArg::Invariant(string_ty)],
            None,
            Nullability::Unknown
        )
    );

    // Parameterized generic subclass: T -> Forward::X, List<U> -> List<Long>.
    let fwd_accept = member_parameters(db, &fim, forward, base, accept_idx).expect("Fwd.accept");
    assert_eq!(
        fwd_accept.types[0],
        tp(db, forward, 0, Nullability::Unknown)
    );
    assert_eq!(
        fwd_accept.types[1],
        applied(
            db,
            list_id,
            &[TypeArg::Invariant(long_ty)],
            None,
            Nullability::Unknown
        )
    );

    // Raw subclass erases class params AND generic method type parameters!
    let raw_accept = member_parameters(db, &fim, raw_sub, base, accept_idx).expect("Raw.accept");
    assert_eq!(raw_accept.types[0], number_ty);
    assert_eq!(raw_accept.types[1], unknown_bare(db, list_id));

    let sub_gen = member_parameters(db, &fim, sub, base, gen_idx).expect("Sub.gen");
    assert!(sub_gen.is_generic());
    assert!(sub_gen.method_owner.is_some());

    let raw_gen = member_parameters(db, &fim, raw_sub, base, gen_idx).expect("Raw.gen");
    // Reached raw -> method type parameters are gone (JLS 4.8).
    assert!(!raw_gen.is_generic());
    assert_eq!(raw_gen.types[0], number_ty);
    assert_eq!(raw_gen.types[1], number_ty);
}

#[test]
fn member_parameters_inner_class_enclosing_type_param_substitution() {
    let (tdb, file) = java_workspace(
        "package p;\n\
         class Standard<R, C, V> {\n\
             class Row {\n\
                 void put(C col, V val) {}\n\
             }\n\
         }\n\
         class Tree<R, C, V> extends Standard<R, C, V> {\n\
             class TreeRow extends Row {\n\
                 void put(C col, V val) {}\n\
             }\n\
         }\n\
         class StringTable extends Standard<String, Integer, Long> {\n\
             class StringRow extends Row {\n\
                 void put(Integer col, Long val) {}\n\
             }\n\
         }\n",
    );
    let db = tdb.db();
    let fim = fim_of(db, file);
    let view = view_of(db, file);

    let standard = class_id(db, view, "p", "Standard");
    let row = nested_id(db, view, standard, "Row");
    let tree = class_id(db, view, "p", "Tree");
    let tree_row = nested_id(db, view, tree, "TreeRow");
    let string_table = class_id(db, view, "p", "StringTable");
    let string_row = nested_id(db, view, string_table, "StringRow");

    let row_put = member_index(db, view, row, "put");
    let tree_row_put = member_index(db, view, tree_row, "put");
    let string_row_put = member_index(db, view, string_row, "put");

    let inherited_in_tree =
        member_parameters(db, &fim, tree_row, row, row_put).expect("Row.put in TreeRow");
    let declared_in_tree =
        member_parameters(db, &fim, tree_row, tree_row, tree_row_put).expect("TreeRow.put");
    assert_eq!(inherited_in_tree.types, declared_in_tree.types);
    assert_eq!(
        declared_in_tree.subsignature(db, tree_row, &inherited_in_tree),
        Some(true)
    );

    let inherited_in_str =
        member_parameters(db, &fim, string_row, row, row_put).expect("Row.put in StringRow");
    let declared_in_str =
        member_parameters(db, &fim, string_row, string_row, string_row_put).expect("StringRow.put");
    assert_eq!(
        inherited_in_str.types[0],
        unknown_bare(db, class_id(db, view, "java.lang", "Integer"))
    );
    assert_eq!(
        inherited_in_str.types[1],
        unknown_bare(db, class_id(db, view, "java.lang", "Long"))
    );
    assert_eq!(
        declared_in_str.subsignature(db, string_row, &inherited_in_str),
        Some(true)
    );
}

#[test]
fn member_parameters_kotlin_varargs_local_anonymous_and_bytecode() {
    let mut tdb = TestDb::new();
    let _reader = install_memory_classpath(
        tdb.db_mut(),
        &[(
            "lib/Repo",
            ClassFileBuilder::build(
                &ClassSpec::new("lib/Repo")
                    .sig("<E:Ljava/lang/Object;>Ljava/lang/Object;")
                    .methods(&[MethodSpec::new("save", "(Ljava/lang/Object;)V").sig("(TE;)V")]),
            ),
        )],
    );
    tdb.add_java(JAVA_STD_STUBS);
    let (java_sf, java_file) = tdb.add_java(
        "package p;\n\
         class StrRepo extends lib.Repo<String> {}\n\
         class Host {\n\
             <M> void run() {\n\
                 class Local extends lib.Repo<M> {\n\
                     void push(M item) {}\n\
                 }\n\
                 new lib.Repo<String>() {\n\
                     void save(String s) {}\n\
                 };\n\
             }\n\
         }\n",
    );
    tdb.add_kotlin("package kotlin\nclass Any\nclass String\nclass Int\n");
    let (_, kt_file) = tdb.add_kotlin(
        "package k\n\
         open class KBox<T> {\n\
             open fun take(item: T, vararg extra: String) {}\n\
         }\n\
         class KStrBox : KBox<String>()\n",
    );
    tdb.seal_workspace();
    let db = tdb.db();
    let jfim = fim_of(db, java_file);
    let kfim = fim_of(db, kt_file);
    let jview = view_of(db, java_file);
    let kview = view_of(db, kt_file);

    // Bytecode method inherited by Java subclass.
    let repo = classpath_type_id(db, "lib", "Repo").expect("lib.Repo");
    let str_repo = class_id(db, jview, "p", "StrRepo");
    let save_idx = member_index(db, jview, repo, "save");
    let str_save = member_parameters(db, &jfim, str_repo, repo, save_idx).expect("StrRepo.save");
    assert_eq!(
        str_save.types[0],
        unknown_bare(db, class_id(db, jview, "java.lang", "String"))
    );

    // Local & anonymous classes.
    let (host_run, bwsm) = body_with_local_class(db, java_sf);
    let local = local_class_type_id(db, &bwsm.body, host_run, 0).expect("Local");
    let anon = anonymous_class_type_id(db, host_run, 0);
    let push_idx = local_member_index(db, local, "push");
    let anon_save_idx = local_member_index(db, anon, "save");

    let local_push = member_parameters(db, &jfim, local, local, push_idx).expect("Local.push");
    let local_save = member_parameters(db, &jfim, local, repo, save_idx).expect("Local.save");
    assert_eq!(local_push.types, local_save.types);

    let anon_save = member_parameters(db, &jfim, anon, anon, anon_save_idx).expect("Anon.save");
    let anon_inherited =
        member_parameters(db, &jfim, anon, repo, save_idx).expect("Anon inherited save");
    assert_eq!(
        anon_save.subsignature(db, anon, &anon_inherited),
        Some(true)
    );

    // Kotlin generic subclass with varargs.
    let kbox = class_id(db, kview, "k", "KBox");
    let kstr = class_id(db, kview, "k", "KStrBox");
    let take_idx = member_index(db, kview, kbox, "take");
    let ktake = member_parameters(db, &kfim, kstr, kbox, take_idx).expect("KStrBox.take");
    assert_eq!(ktake.types.len(), 2);
    assert!(ktake.varargs);
    assert_eq!(ktake.types[0].nullability(db), Nullability::Unknown);
}

#[test]
fn subsignature_covers_alpha_renaming_bounds_raw_erasure_and_wildcards() {
    let (tdb, file) = java_workspace(
        "package p;\n\
         import java.util.List;\n\
         interface A {}\n\
         interface B {}\n\
         class SigHost {\n\
             <T> void m1(T x) {}\n\
             <U> void m2(U y) {}\n\
             <U extends Object> void m3(U y) {}\n\
             <T, U> void m4(T a, U b) {}\n\
             <X, Y> void m5(X a, Y b) {}\n\
             <X, Y> void m6(Y a, X b) {}\n\
             <T extends A & B> void m7(T x) {}\n\
             <U extends B & A> void m8(U x) {}\n\
             <T extends Number> void m9(T x) {}\n\
             <U extends CharSequence> void m10(U x) {}\n\
             void mObj(Object x) {}\n\
             void mNum(Number x) {}\n\
             void mListStr(List<String> x) {}\n\
             void mListRaw(List x) {}\n\
             void mWildStar(Iterable<?> x) {}\n\
             void mWildObj(Iterable<? extends Object> x) {}\n\
             void mWildNum(Iterable<? extends Number> x) {}\n\
             void mWildSupNum(Iterable<? super Number> x) {}\n\
             void mTwo(Object a, Object b) {}\n\
         }\n",
    );
    let db = tdb.db();
    let fim = fim_of(db, file);
    let view = view_of(db, file);
    let host = class_id(db, view, "p", "SigHost");

    let mp = |name: &str| {
        let idx = member_index(db, view, host, name);
        member_parameters(db, &fim, host, host, idx).expect(name)
    };

    let m1 = mp("m1");
    let m2 = mp("m2");
    let m3 = mp("m3");
    let m4 = mp("m4");
    let m5 = mp("m5");
    let m6 = mp("m6");
    let m7 = mp("m7");
    let m8 = mp("m8");
    let m9 = mp("m9");
    let m10 = mp("m10");
    let m_obj = mp("mObj");
    let m_num = mp("mNum");
    let m_list_str = mp("mListStr");
    let m_list_raw = mp("mListRaw");
    let m_wild_star = mp("mWildStar");
    let m_wild_obj = mp("mWildObj");
    let m_wild_num = mp("mWildNum");
    let m_wild_sup = mp("mWildSupNum");
    let m_two = mp("mTwo");

    // Alpha-renaming single type parameter, including implicit vs explicit Object bound.
    assert_eq!(m1.subsignature(db, host, &m2), Some(true));
    assert_eq!(m2.subsignature(db, host, &m1), Some(true));
    assert_eq!(m1.subsignature(db, host, &m3), Some(true));
    assert_eq!(m3.subsignature(db, host, &m1), Some(true));

    // Multi-param alpha-renaming: aligned vs swapped.
    assert_eq!(m4.subsignature(db, host, &m5), Some(true));
    assert_eq!(m4.subsignature(db, host, &m6), Some(false));

    // Intersection bounds in different declaration order match.
    assert_eq!(m7.subsignature(db, host, &m8), Some(true));
    assert_eq!(m8.subsignature(db, host, &m7), Some(true));

    // Distinct bounds do not match.
    assert_eq!(m9.subsignature(db, host, &m10), Some(false));
    assert_eq!(m1.subsignature(db, host, &m9), Some(false));

    // Different parameter counts.
    assert_eq!(m_obj.subsignature(db, host, &m_two), Some(false));

    // Non-generic erasure is a subsignature of generic, NOT vice versa (JLS 8.4.2).
    assert_eq!(m_obj.subsignature(db, host, &m1), Some(true));
    assert_eq!(m1.subsignature(db, host, &m_obj), Some(false));
    assert_eq!(m_num.subsignature(db, host, &m9), Some(true));
    assert_eq!(m9.subsignature(db, host, &m_num), Some(false));

    // Raw erasure is a subsignature of parameterized, NOT vice versa.
    assert_eq!(m_list_raw.subsignature(db, host, &m_list_str), Some(true));
    assert_eq!(m_list_str.subsignature(db, host, &m_list_raw), Some(false));

    // `? extends Object` equals `?` (JLS 4.5.1), distinct from `? extends Number` and `? super Number`.
    assert_eq!(m_wild_star.subsignature(db, host, &m_wild_obj), Some(true));
    assert_eq!(m_wild_obj.subsignature(db, host, &m_wild_star), Some(true));
    assert_eq!(m_wild_star.subsignature(db, host, &m_wild_num), Some(false));
    assert_eq!(m_wild_num.subsignature(db, host, &m_wild_sup), Some(false));
}

#[test]
fn clash_parameters_retains_unresolved_types_to_prove_or_defer_mismatch() {
    let (tdb, file) = java_workspace(
        "package p;\n\
         class Host {\n\
             void a(Missing x, int y) {}\n\
             void b(Missing x, String y) {}\n\
             void c(Missing x, int y) {}\n\
             <T extends Missing> void badBound(T x) {}\n\
         }\n",
    );
    let db = tdb.db();
    let fim = fim_of(db, file);
    let view = view_of(db, file);
    let host = class_id(db, view, "p", "Host");

    let a_idx = member_index(db, view, host, "a");
    let b_idx = member_index(db, view, host, "b");
    let c_idx = member_index(db, view, host, "c");
    let bad_bound_idx = member_index(db, view, host, "badBound");

    // member_parameters rejects unresolved parameter types.
    assert_eq!(member_parameters(db, &fim, host, host, a_idx), None);

    // clash_parameters keeps unresolved arguments so other positions can still disprove a clash.
    let ca = clash_parameters(db, &fim, host, host, a_idx).expect("clash a");
    let cb = clash_parameters(db, &fim, host, host, b_idx).expect("clash b");
    let cc = clash_parameters(db, &fim, host, host, c_idx).expect("clash c");

    // Position 1 (`int` vs `String`) proves non-subsignature despite Error in position 0.
    assert_eq!(ca.subsignature(db, host, &cb), Some(false));
    // All concrete positions match and Error is present -> unknown (`None`).
    assert_eq!(ca.subsignature(db, host, &cc), None);
    // Unresolved type-parameter bound still causes clash_parameters to return None.
    assert_eq!(clash_parameters(db, &fim, host, host, bad_bound_idx), None);
}

// ============================================================================
// potentially_ambiguous (JLS 15.12.2 / javac overloads lint)
// ============================================================================

#[test]
fn potentially_ambiguous_functional_interfaces_arities_and_non_functional_pairs() {
    let (tdb, file) = java_workspace(
        "package p;\n\
         import java.util.List;\n\
         interface Func1A<T> { void apply(T x); }\n\
         interface Func1B<T> { boolean test(T x); }\n\
         interface SubFunc1A<T> extends Func1A<T> {}\n\
         interface Func2A<A, B> { void accept(A a, B b); }\n\
         interface Func2B<A, B> { boolean check(A a, B b); }\n\
         interface Func0A { void run(); }\n\
         interface Func0B { String get(); }\n\
         interface NotFuncZero {}\n\
         interface NotFuncTwo { void a(); void b(); }\n\
         sealed interface SealedFunc permits SealedImpl { void apply(String s); }\n\
         final class SealedImpl implements SealedFunc { public void apply(String s) {} }\n\
         class Overloads {\n\
             void f1a(Func1A<String> f) {}\n\
             void f1b(Func1B<String> f) {}\n\
             void f1sub(SubFunc1A<String> f) {}\n\
             void f2a(Func2A<String, Integer> f) {}\n\
             void f2b(Func2B<String, Integer> f) {}\n\
             void f0a(Func0A f) {}\n\
             void f0b(Func0B f) {}\n\
             void nf0(NotFuncZero f) {}\n\
             void nf2(NotFuncTwo f) {}\n\
             void sf(SealedFunc f) {}\n\
             void obj(Object o) {}\n\
             void str(String s) {}\n\
             void primInt(int x) {}\n\
             void primLong(long x) {}\n\
             void mixedObj(Object o, Func1A<String> f) {}\n\
             void mixedStr(String s, Func1B<String> f) {}\n\
             void mixedInt(int x, Func1A<String> f) {}\n\
             void mixedLong(long x, Func1B<String> f) {}\n\
             void mixedInteger(Integer x, Func1B<String> f) {}\n\
             void mixedRaw(List l, Func1A<String> f) {}\n\
             void mixedParam(List<String> l, Func1B<String> f) {}\n\
         }\n",
    );
    let db = tdb.db();
    let fim = fim_of(db, file);
    let view = view_of(db, file);
    let ov = class_id(db, view, "p", "Overloads");

    let mp = |name: &str| {
        let idx = member_index(db, view, ov, name);
        member_parameters(db, &fim, ov, ov, idx).expect(name)
    };

    // Unrelated functional interfaces of the same positive arity are potentially ambiguous.
    assert!(potentially_ambiguous(db, &mp("f1a"), &mp("f1b")));
    assert!(potentially_ambiguous(db, &mp("f1b"), &mp("f1a")));
    assert!(potentially_ambiguous(db, &mp("f2a"), &mp("f2b")));

    // 0-arity functional interfaces are NOT flagged (arity must be > 0).
    assert!(!potentially_ambiguous(db, &mp("f0a"), &mp("f0b")));

    // Different arities are not potentially ambiguous.
    assert!(!potentially_ambiguous(db, &mp("f1a"), &mp("f2a")));
    assert!(!potentially_ambiguous(db, &mp("f0a"), &mp("f1a")));

    // Identical or subtype-related functional interfaces are related, not ambiguous.
    assert!(!potentially_ambiguous(db, &mp("f1a"), &mp("f1a")));
    assert!(!potentially_ambiguous(db, &mp("f1a"), &mp("f1sub")));
    assert!(!potentially_ambiguous(db, &mp("f1sub"), &mp("f1a")));

    // Non-functional interfaces (0 abstract, 2 abstract, sealed Java interface) are never ambiguous.
    assert!(!potentially_ambiguous(db, &mp("f1a"), &mp("nf0")));
    assert!(!potentially_ambiguous(db, &mp("f1a"), &mp("nf2")));
    assert!(!potentially_ambiguous(db, &mp("f1a"), &mp("sf")));

    // Related non-functional overloads need at least one functional position -> false.
    assert!(!potentially_ambiguous(db, &mp("obj"), &mp("str")));
    assert!(!potentially_ambiguous(db, &mp("primInt"), &mp("primLong")));

    // Related prefix (reference subtyping or primitive widening) + same-arity functional -> true.
    assert!(potentially_ambiguous(db, &mp("mixedObj"), &mp("mixedStr")));
    assert!(potentially_ambiguous(db, &mp("mixedInt"), &mp("mixedLong")));

    // Boxing (`int` vs `Integer`) is NOT subtyping in `related` -> false.
    assert!(!potentially_ambiguous(
        db,
        &mp("mixedInt"),
        &mp("mixedInteger")
    ));
    // Unrelated prefix (`String` vs `Integer`) -> false.
    assert!(!potentially_ambiguous(
        db,
        &mp("mixedStr"),
        &mp("mixedInteger")
    ));
    // `List<String>` is a strict subtype of raw `List` (JLS 4.10.2) -> true.
    assert!(potentially_ambiguous(
        db,
        &mp("mixedRaw"),
        &mp("mixedParam")
    ));
}

#[test]
fn potentially_ambiguous_varargs_padding_and_generic_method_renaming() {
    let (tdb, file) = java_workspace(
        "package p;\n\
         interface Consumer1<T> { void accept(T x); }\n\
         interface Predicate1<T> { boolean test(T x); }\n\
         class VarGenOverloads {\n\
             void v1(Object o, Consumer1<String>... fs) {}\n\
             void fixed2(String s, Predicate1<String> f1, Predicate1<String> f2) {}\n\
             void fixed1(String s) {}\n\
             void v2(String s, Predicate1<String> f1, Predicate1<String>... rest) {}\n\
             <T> void genA(T x, Consumer1<T> f) {}\n\
             <U> void genB(U x, Predicate1<U> f) {}\n\
             <U extends Number> void genNum(U x, Predicate1<U> f) {}\n\
             void nonGenObj(Object x, Predicate1<Object> f) {}\n\
         }\n",
    );
    let db = tdb.db();
    let fim = fim_of(db, file);
    let view = view_of(db, file);
    let host = class_id(db, view, "p", "VarGenOverloads");

    let mp = |name: &str| {
        let idx = member_index(db, view, host, name);
        member_parameters(db, &fim, host, host, idx).expect(name)
    };

    // Varargs padded to match fixed arity 3: Object~String, Consumer1~Predicate1 x2 -> true.
    assert!(potentially_ambiguous(db, &mp("v1"), &mp("fixed2")));
    assert!(potentially_ambiguous(db, &mp("fixed2"), &mp("v1")));
    // Varargs vs varargs of different declared lengths -> padded to max length -> true.
    assert!(potentially_ambiguous(db, &mp("v1"), &mp("v2")));
    // Fixed arity 1 vs fixed arity 3 (neither varargs) -> false.
    assert!(!potentially_ambiguous(db, &mp("fixed1"), &mp("fixed2")));
    // Fixed arity 1 vs varargs min-arity 2 (fixed1 cannot be padded to 2) -> false.
    assert!(!potentially_ambiguous(db, &mp("v1"), &mp("fixed1")));

    // Generic methods with matching bounds rename U -> T, making pos 0 related -> true.
    assert!(potentially_ambiguous(db, &mp("genA"), &mp("genB")));
    // Mismatched bounds leave T and U as distinct rigid variables -> pos 0 unrelated -> false.
    assert!(!potentially_ambiguous(db, &mp("genA"), &mp("genNum")));
    // Generic unbounded T vs non-generic Object: T <: Object -> related -> true.
    assert!(potentially_ambiguous(db, &mp("genA"), &mp("nonGenObj")));
}

// ============================================================================
// type_variable_parameters
// ============================================================================

#[test]
fn type_variable_parameters_identifies_class_method_ctor_and_bytecode_type_vars() {
    let mut tdb = TestDb::new();
    let _reader = install_memory_classpath(
        tdb.db_mut(),
        &[(
            "lib/Gen",
            ClassFileBuilder::build(
                &ClassSpec::new("lib/Gen")
                    .sig("<C:Ljava/lang/Object;>Ljava/lang/Object;")
                    .methods(&[MethodSpec::new(
                        "mix",
                        "(Ljava/lang/Object;Ljava/lang/String;Ljava/lang/Object;[Ljava/lang/Object;)V",
                    )
                    .sig("<M:Ljava/lang/Object;>(TC;Ljava/lang/String;TM;[TM;)V")]),
            ),
        )],
    );
    tdb.add_java(JAVA_STD_STUBS);
    tdb.add_java(JAVA_UTIL_STUBS);
    let (_, file) = tdb.add_java(
        "package p;\n\
         import java.util.List;\n\
         @interface Marker {}\n\
         class T {}\n\
         class Host<T> {\n\
             int field;\n\
             <K> Host(K k, T t, int n) {}\n\
             <U> void mix(T a, @Marker U b, p.T c, List<T> d, T[] e, int f) {}\n\
         }\n",
    );
    tdb.seal_workspace();
    let db = tdb.db();
    let view = view_of(db, file);

    let host = class_id(db, view, "p", "Host");
    let field_idx = member_index(db, view, host, "field");
    let mix_idx = member_index(db, view, host, "mix");
    let ctor_idx = ctor_indices(db, view, host)[0];

    // Non-method and out-of-bounds return empty Vec.
    assert!(type_variable_parameters(db, view, host, field_idx).is_empty());
    assert!(type_variable_parameters(db, view, host, 99).is_empty());

    // Constructor: K (true), T (true), int (false).
    assert_eq!(
        type_variable_parameters(db, view, host, ctor_idx),
        vec![true, true, false]
    );

    // Method: T (true), @Marker U (true), qualified p.T (false!), List<T> (false), T[] (false), int (false).
    assert_eq!(
        type_variable_parameters(db, view, host, mix_idx),
        vec![true, true, false, false, false, false]
    );

    // Bytecode: TypeVariable(C) -> true, String -> false, TypeVariable(M) -> true, Array(M) -> false.
    let gen_id = classpath_type_id(db, "lib", "Gen").expect("lib.Gen");
    let bc_mix = member_index(db, view, gen_id, "mix");
    assert_eq!(
        type_variable_parameters(db, view, gen_id, bc_mix),
        vec![true, false, true, false]
    );
}
