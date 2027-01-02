// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Predefined JDK nullability signatures and bytecode inherited composition.

use super::*;

#[test]
fn inherited_predefined_jdk_signatures_direct_and_subclassed() {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_CORE_STUBS);
    tdb.add_java(JAVA_UTIL_STUBS);
    tdb.add_java(JAVA_FUNC_STREAM_STUBS);
    tdb.add_java(JAVA_STREAM_STUB);
    let (_, kt_file) = tdb.add_kotlin("fun caller() {}\n");
    tdb.add_java(
        "\
package p;
import java.util.List;
import java.util.Map;
import java.util.function.BiFunction;
public class GenericMap<A, B> implements Map<A, B> {
    public B putIfAbsent(A key, B value) { return value; }
    public B computeIfAbsent(A key, java.util.function.Function<? super A, ? extends B> f) { return null; }
    public B merge(A key, B value, BiFunction<? super B, ? super B, ? extends B> fn) { return value; }
    public B replace(A key, B value) { return value; }
    public boolean replace(A key, B oldValue, B newValue) { return false; }
}
public class StringIntMap implements Map<String, Integer> {
    public Integer putIfAbsent(String key, Integer value) { return value; }
    public Integer computeIfAbsent(String key, java.util.function.Function<? super String, ? extends Integer> f) { return null; }
    public Integer merge(String key, Integer value, BiFunction<? super Integer, ? super Integer, ? extends Integer> fn) { return value; }
    public Integer replace(String key, Integer value) { return value; }
    public boolean replace(String key, Integer oldValue, Integer newValue) { return false; }
}
public class MyList<X> implements List<X> {
    public boolean add(X e) { return true; }
    public X get(int index) { return null; }
    public void addFirst(X e) {}
    public void addLast(X e) {}
    public X removeFirst() { return null; }
    public X removeLast() { return null; }
    public java.util.stream.Stream<X> stream() { return null; }
    public java.util.stream.Stream<X> parallelStream() { return null; }
    public java.util.Spliterator<X> spliterator() { return null; }
    public boolean removeIf(java.util.function.Predicate<? super X> filter) { return false; }
}
",
    );
    tdb.seal_workspace();

    let db = tdb.db();
    let fim = fim_of(db, kt_file);
    let ctx = scope(db, kt_file, &fim);

    // 1. Direct predefined signatures on java.util.Optional (of, ofNullable, empty, get).
    let optional_id = class_id(db, ctx.view, "java.util", "Optional");
    for (name, expect_param_dnn) in [("of", true), ("ofNullable", false)] {
        let idx = member_index(db, ctx.view, optional_id, name);
        let tp_owner =
            method_type_param_owner_in_view(db, ctx.view, optional_id, idx).expect("tp owner");
        let tp_flex = Type::new(
            db,
            TypeKind::TypeParam {
                owner: tp_owner,
                index: 0,
            },
            Nullability::Unknown,
        );
        let (p_refs, r_ref) = source_member_refs(db, ctx.view, optional_id, idx);
        let mut params = [tp_flex];
        let mut ret = Some(applied(
            db,
            optional_id,
            &[TypeArg::Invariant(tp_flex)],
            None,
            Nullability::Unknown,
        ));
        enhance_java_member_signature(
            ctx,
            optional_id,
            idx,
            &p_refs,
            r_ref.as_ref(),
            &mut params,
            &mut ret,
        );
        if expect_param_dnn {
            assert!(is_dnn_of(db, params[0], tp_owner, 0), "{name}");
        } else {
            assert_eq!(params[0].nullability(db), Nullability::Nullable, "{name}");
        }
        let ret_opt = ret.expect("Optional ret");
        assert_eq!(ret_opt.nullability(db), Nullability::NotNull);
        let TypeKind::Applied { args, .. } = ret_opt.kind(db) else {
            panic!("expected Applied Optional");
        };
        let TypeArg::Invariant(arg) = args[0] else {
            panic!("expected Invariant");
        };
        assert!(is_dnn_of(db, arg, tp_owner, 0), "{name} arg");
    }

    let empty_idx = member_index(db, ctx.view, optional_id, "empty");
    let empty_owner =
        method_type_param_owner_in_view(db, ctx.view, optional_id, empty_idx).expect("empty");
    let empty_tp = Type::new(
        db,
        TypeKind::TypeParam {
            owner: empty_owner,
            index: 0,
        },
        Nullability::Unknown,
    );
    let (p_refs, r_ref) = source_member_refs(db, ctx.view, optional_id, empty_idx);
    let mut ret = Some(applied(
        db,
        optional_id,
        &[TypeArg::Invariant(empty_tp)],
        None,
        Nullability::Unknown,
    ));
    enhance_java_member_signature(
        ctx,
        optional_id,
        empty_idx,
        &p_refs,
        r_ref.as_ref(),
        &mut [],
        &mut ret,
    );
    let empty_ret = ret.expect("empty ret");
    assert_eq!(empty_ret.nullability(db), Nullability::NotNull);
    let TypeKind::Applied {
        args: empty_args, ..
    } = empty_ret.kind(db)
    else {
        panic!("expected Applied Optional");
    };
    let TypeArg::Invariant(empty_arg) = empty_args[0] else {
        panic!("expected Invariant");
    };
    assert!(is_dnn_of(db, empty_arg, empty_owner, 0));

    let get_idx = member_index(db, ctx.view, optional_id, "get");
    let (p_refs, r_ref) = source_member_refs(db, ctx.view, optional_id, get_idx);
    let mut ret = Some(Type::new(
        db,
        TypeKind::TypeParam {
            owner: optional_id,
            index: 0,
        },
        Nullability::Unknown,
    ));
    enhance_java_member_signature(
        ctx,
        optional_id,
        get_idx,
        &p_refs,
        r_ref.as_ref(),
        &mut [],
        &mut ret,
    );
    assert!(is_dnn_of(db, ret.expect("Optional.get"), optional_id, 0));

    // 2. Direct Collection.stream() (&[N, N]) vs Collection.spliterator() (&[N, P]).
    let coll_id = class_id(db, ctx.view, "java.util", "Collection");
    let stream_id = class_id(db, ctx.view, "java.util.stream", "Stream");
    let split_id = class_id(db, ctx.view, "java.util", "Spliterator");
    let coll_e = Type::new(
        db,
        TypeKind::TypeParam {
            owner: coll_id,
            index: 0,
        },
        Nullability::Unknown,
    );

    let stream_idx = member_index(db, ctx.view, coll_id, "stream");
    let (p_refs, r_ref) = source_member_refs(db, ctx.view, coll_id, stream_idx);
    let mut ret = Some(applied(
        db,
        stream_id,
        &[TypeArg::Invariant(coll_e)],
        None,
        Nullability::Unknown,
    ));
    enhance_java_member_signature(
        ctx,
        coll_id,
        stream_idx,
        &p_refs,
        r_ref.as_ref(),
        &mut [],
        &mut ret,
    );
    assert_eq!(
        ret,
        Some(applied(
            db,
            stream_id,
            &[TypeArg::Invariant(
                coll_e.with_top_nullability(db, Nullability::NotNull)
            )],
            None,
            Nullability::NotNull
        ))
    );

    let split_idx = member_index(db, ctx.view, coll_id, "spliterator");
    let (p_refs, r_ref) = source_member_refs(db, ctx.view, coll_id, split_idx);
    let mut ret = Some(applied(
        db,
        split_id,
        &[TypeArg::Invariant(coll_e)],
        None,
        Nullability::Unknown,
    ));
    enhance_java_member_signature(
        ctx,
        coll_id,
        split_idx,
        &p_refs,
        r_ref.as_ref(),
        &mut [],
        &mut ret,
    );
    assert_eq!(
        ret,
        Some(applied(
            db,
            split_id,
            &[TypeArg::Invariant(coll_e)],
            None,
            Nullability::NotNull
        ))
    );

    // 3. Generic Java subclass inheriting Map.putIfAbsent & Map.merge.
    let gmap = class_id(db, ctx.view, "p", "GenericMap");
    let bifn_id = class_id(db, ctx.view, "java.util.function", "BiFunction");
    let tp_a = Type::new(
        db,
        TypeKind::TypeParam {
            owner: gmap,
            index: 0,
        },
        Nullability::Unknown,
    );
    let tp_b = Type::new(
        db,
        TypeKind::TypeParam {
            owner: gmap,
            index: 1,
        },
        Nullability::Unknown,
    );

    let pia_idx = member_index(db, ctx.view, gmap, "putIfAbsent");
    let (p_refs, r_ref) = source_member_refs(db, ctx.view, gmap, pia_idx);
    let mut params = [tp_a, tp_b];
    let mut ret = Some(tp_b);
    enhance_java_member_signature(
        ctx,
        gmap,
        pia_idx,
        &p_refs,
        r_ref.as_ref(),
        &mut params,
        &mut ret,
    );
    assert_eq!(params[0].nullability(db), Nullability::NotNull);
    assert_eq!(params[1].nullability(db), Nullability::NotNull);
    assert_eq!(ret.expect("ret").nullability(db), Nullability::Nullable);

    let merge_idx = member_index(db, ctx.view, gmap, "merge");
    let (p_refs, r_ref) = source_member_refs(db, ctx.view, gmap, merge_idx);
    let bifn_ty = applied(
        db,
        bifn_id,
        &[
            TypeArg::Contravariant(tp_b),
            TypeArg::Contravariant(tp_b),
            TypeArg::Covariant(tp_b),
        ],
        None,
        Nullability::Unknown,
    );
    let mut params = [tp_a, tp_b, bifn_ty];
    let mut ret = Some(tp_b);
    enhance_java_member_signature(
        ctx,
        gmap,
        merge_idx,
        &p_refs,
        r_ref.as_ref(),
        &mut params,
        &mut ret,
    );
    assert_eq!(params[0].nullability(db), Nullability::NotNull);
    assert!(is_dnn_of(db, params[1], gmap, 1));
    assert_eq!(params[2].nullability(db), Nullability::NotNull);
    let TypeKind::Applied { args: fn_args, .. } = params[2].kind(db) else {
        panic!("expected Applied BiFunction");
    };
    let [
        TypeArg::Contravariant(arg0),
        TypeArg::Contravariant(arg1),
        TypeArg::Covariant(arg2),
    ] = fn_args.as_ref()
    else {
        panic!("expected wildcard BiFunction args");
    };
    assert!(is_dnn_of(db, *arg0, gmap, 1));
    assert!(is_dnn_of(db, *arg1, gmap, 1));
    assert_eq!(arg2.nullability(db), Nullability::Nullable);
    assert_eq!(
        ret.expect("merge ret").nullability(db),
        Nullability::Nullable
    );

    // 4. Concrete subclass StringIntMap substitutes K -> String!, V -> Int! through owner_reach:
    // bare K/V keep their platform argument nullability, V? becomes Nullable, and V & Any (in merge) becomes NotNull.
    let simap = class_id(db, ctx.view, "p", "StringIntMap");
    let pia_idx = member_index(db, ctx.view, simap, "putIfAbsent");
    let (p_refs, r_ref) = source_member_refs(db, ctx.view, simap, pia_idx);
    let str_flex = kt_string(db, ctx.view, Nullability::Unknown);
    let int_flex = kt_int(db, ctx.view, Nullability::Unknown);
    let mut params = [str_flex, int_flex];
    let mut ret = Some(int_flex);
    enhance_java_member_signature(
        ctx,
        simap,
        pia_idx,
        &p_refs,
        r_ref.as_ref(),
        &mut params,
        &mut ret,
    );
    assert_eq!(params[0].nullability(db), Nullability::Unknown);
    assert_eq!(params[1].nullability(db), Nullability::Unknown);
    assert_eq!(ret.expect("ret").nullability(db), Nullability::Nullable);

    let smerge_idx = member_index(db, ctx.view, simap, "merge");
    let (p_refs, r_ref) = source_member_refs(db, ctx.view, simap, smerge_idx);
    let bifn_id = class_id(db, ctx.view, "java.util.function", "BiFunction");
    let bifn_int = applied(
        db,
        bifn_id,
        &[
            TypeArg::Contravariant(int_flex),
            TypeArg::Contravariant(int_flex),
            TypeArg::Covariant(int_flex),
        ],
        None,
        Nullability::Unknown,
    );
    let mut params = [str_flex, int_flex, bifn_int];
    let mut ret = Some(int_flex);
    enhance_java_member_signature(
        ctx,
        simap,
        smerge_idx,
        &p_refs,
        r_ref.as_ref(),
        &mut params,
        &mut ret,
    );
    assert_eq!(params[0].nullability(db), Nullability::Unknown);
    assert_eq!(params[1].nullability(db), Nullability::NotNull);
    assert_eq!(params[2].nullability(db), Nullability::NotNull);
    assert_eq!(
        ret.expect("merge ret").nullability(db),
        Nullability::Nullable
    );

    // 5. Subclass MyList<X> inherits java.util.List.addFirst & removeFirst.
    let mylist = class_id(db, ctx.view, "p", "MyList");
    let tp_x = Type::new(
        db,
        TypeKind::TypeParam {
            owner: mylist,
            index: 0,
        },
        Nullability::Unknown,
    );
    let af_idx = member_index(db, ctx.view, mylist, "addFirst");
    let (p_refs, r_ref) = source_member_refs(db, ctx.view, mylist, af_idx);
    let mut params = [tp_x];
    let mut ret = None;
    enhance_java_member_signature(
        ctx,
        mylist,
        af_idx,
        &p_refs,
        r_ref.as_ref(),
        &mut params,
        &mut ret,
    );
    assert_eq!(params[0].nullability(db), Nullability::NotNull);

    let rf_idx = member_index(db, ctx.view, mylist, "removeFirst");
    let (p_refs, r_ref) = source_member_refs(db, ctx.view, mylist, rf_idx);
    let mut ret = Some(tp_x);
    enhance_java_member_signature(
        ctx,
        mylist,
        rf_idx,
        &p_refs,
        r_ref.as_ref(),
        &mut [],
        &mut ret,
    );
    assert_eq!(ret.expect("ret").nullability(db), Nullability::NotNull);
}

#[test]
fn inherited_skips_static_private_constructors_and_any_methods() {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_CORE_STUBS);
    let (_, kt_file) = tdb.add_kotlin(
        "\
package p
interface Contract {
    fun helper(x: String): String
    fun secret(x: String): String
}
",
    );
    tdb.add_java(
        "\
package p;
public class Sub implements Contract {
    public Sub(String s) {}
    public static String helper(String x) { return x; }
    private String secret(String x) { return x; }
    public String toString() { return \"sub\"; }
    public boolean equals(Object o) { return false; }
}
",
    );
    tdb.seal_workspace();

    let db = tdb.db();
    let fim = fim_of(db, kt_file);
    let ctx = scope(db, kt_file, &fim);
    let owner = class_id(db, ctx.view, "p", "Sub");
    let str_flex = kt_string(db, ctx.view, Nullability::Unknown);
    let any_flex = builtin(db, ctx.view, "Any").with_top_nullability(db, Nullability::Unknown);

    for name in ["helper", "secret"] {
        let idx = member_index(db, ctx.view, owner, name);
        let (p_refs, r_ref) = source_member_refs(db, ctx.view, owner, idx);
        let mut params = [str_flex];
        let mut ret = Some(str_flex);
        enhance_java_member_signature(
            ctx,
            owner,
            idx,
            &p_refs,
            r_ref.as_ref(),
            &mut params,
            &mut ret,
        );
        assert_eq!(params[0].nullability(db), Nullability::Unknown, "{name}");
        assert_eq!(
            ret.expect("ret").nullability(db),
            Nullability::Unknown,
            "{name}"
        );
    }

    let c_idx = ctor_index(db, ctx.view, owner);
    let (p_refs, r_ref) = source_member_refs(db, ctx.view, owner, c_idx);
    let mut params = [str_flex];
    let mut ret = None;
    enhance_java_member_signature(
        ctx,
        owner,
        c_idx,
        &p_refs,
        r_ref.as_ref(),
        &mut params,
        &mut ret,
    );
    assert_eq!(params[0].nullability(db), Nullability::Unknown);

    let ts_idx = member_index(db, ctx.view, owner, "toString");
    let (p_refs, r_ref) = source_member_refs(db, ctx.view, owner, ts_idx);
    let mut ret = Some(str_flex);
    enhance_java_member_signature(
        ctx,
        owner,
        ts_idx,
        &p_refs,
        r_ref.as_ref(),
        &mut [],
        &mut ret,
    );
    assert_eq!(ret.expect("ret").nullability(db), Nullability::Unknown);

    let eq_idx = member_index(db, ctx.view, owner, "equals");
    let (p_refs, r_ref) = source_member_refs(db, ctx.view, owner, eq_idx);
    let mut params = [any_flex];
    let mut ret = Some(builtin(db, ctx.view, "Boolean"));
    enhance_java_member_signature(
        ctx,
        owner,
        eq_idx,
        &p_refs,
        r_ref.as_ref(),
        &mut params,
        &mut ret,
    );
    assert_eq!(params[0].nullability(db), Nullability::Unknown);

    // Out-of-bounds member_index is a safe no-op.
    let mut params = [str_flex];
    let mut ret = Some(str_flex);
    enhance_java_member_signature(ctx, owner, 999, &[], None, &mut params, &mut ret);
    assert_eq!(params[0], str_flex);
    assert_eq!(ret, Some(str_flex));
}

#[test]
fn bytecode_class_composes_annotations_and_inherited_nullability() {
    let bin_sub = build_class(
        &ClassSpec::new("p/BinSub")
            .interfaces(&["p/KParent"])
            .methods(&[
                MethodSpec::new("inheritOnly", "(Ljava/lang/String;)Ljava/lang/String;"),
                MethodSpec::new(
                    "overrideWithUnspecified",
                    "(Ljava/lang/String;)Ljava/lang/String;",
                )
                .anns(&[AnnSpec::vis(DESC_NULLNESS_UNSPECIFIED)])
                .param_anns(&[&[AnnSpec::vis(DESC_NULLNESS_UNSPECIFIED)]]),
                MethodSpec::new("staticHidden", "(Ljava/lang/String;)Ljava/lang/String;")
                    .access(ACC_PUBLIC | ACC_STATIC),
                MethodSpec::new("privateHidden", "(Ljava/lang/String;)Ljava/lang/String;")
                    .access(ACC_PRIVATE),
            ]),
    );

    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_CORE_STUBS);
    let (_, kt_file) = tdb.add_kotlin(
        "\
package p
interface KParent {
    fun inheritOnly(x: String): String?
    fun overrideWithUnspecified(x: String): String
    fun staticHidden(x: String): String
    fun privateHidden(x: String): String
}
",
    );
    tdb.seal_workspace();
    install_memory_classpath(tdb.db_mut(), &[("p/BinSub", bin_sub)]);

    let db = tdb.db();
    let fim = fim_of(db, kt_file);
    let ctx = scope(db, kt_file, &fim);
    let owner = cp_class_id(db, "p", "BinSub");
    assert_eq!(fqn_dotted(db, owner), "p.BinSub");
    let str_flex = kt_string(db, ctx.view, Nullability::Unknown);

    let idx = member_index(db, ctx.view, owner, "inheritOnly");
    let mut params = [str_flex];
    let mut ret = Some(str_flex);
    enhance_java_member_signature(ctx, owner, idx, &[], None, &mut params, &mut ret);
    assert_eq!(params[0].nullability(db), Nullability::NotNull);
    assert_eq!(ret.expect("ret").nullability(db), Nullability::Nullable);

    for stayed_flex in ["overrideWithUnspecified", "staticHidden", "privateHidden"] {
        let idx = member_index(db, ctx.view, owner, stayed_flex);
        let mut params = [str_flex];
        let mut ret = Some(str_flex);
        enhance_java_member_signature(ctx, owner, idx, &[], None, &mut params, &mut ret);
        assert_eq!(
            params[0].nullability(db),
            Nullability::Unknown,
            "{stayed_flex}"
        );
        assert_eq!(
            ret.expect("ret").nullability(db),
            Nullability::Unknown,
            "{stayed_flex}"
        );
    }
}
