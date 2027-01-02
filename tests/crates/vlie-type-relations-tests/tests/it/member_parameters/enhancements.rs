// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

// ============================================================================
// java_enhancements::enhance (exhaustive table + qualifier mechanics)
// ============================================================================

#[test]
fn java_enhancements_covers_every_map_entry_and_qualifier_pattern() {
    let tdb = TestDb::new();
    let db = tdb.db();
    let map_tid = TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::from_segments("java.util", &["Map"]),
    );

    let tv = |n: &str| ref_tv(n, Nullability::Unknown);
    let func = |a: TypeRef, b: TypeRef| {
        ref_named(
            &["java", "util", "function"],
            "Function",
            vec![ref_wild_super(a), ref_wild_extends(b)],
            Nullability::Unknown,
        )
    };
    let bifunc = |a: TypeRef, b: TypeRef, c: TypeRef| {
        ref_named(
            &["java", "util", "function"],
            "BiFunction",
            vec![ref_wild_super(a), ref_wild_super(b), ref_wild_extends(c)],
            Nullability::Unknown,
        )
    };
    let bicons = |a: TypeRef, b: TypeRef| {
        ref_named(
            &["java", "util", "function"],
            "BiConsumer",
            vec![ref_wild_super(a), ref_wild_super(b)],
            Nullability::Unknown,
        )
    };

    // 1. Map.computeIfAbsent(K, Function<? super K, ? extends V>) -> V
    // qualifiers: (&[&[N], &[N, N, N]], &[N])
    let mut params = vec![tv("K"), func(tv("K"), tv("V"))];
    let mut ret = Some(tv("V"));
    assert!(java_enhancements::enhance(
        db,
        map_tid,
        "computeIfAbsent",
        &mut params,
        &mut ret
    ));
    assert_eq!(params[0], ref_tv("K", Nullability::NotNull));
    assert_eq!(
        params[1],
        ref_named(
            &["java", "util", "function"],
            "Function",
            vec![
                ref_wild_super(ref_tv("K", Nullability::NotNull)),
                ref_wild_extends(ref_tv("V", Nullability::NotNull)),
            ],
            Nullability::NotNull,
        )
    );
    assert_eq!(ret, Some(ref_tv("V", Nullability::NotNull)));

    // 2. Map.computeIfPresent(K, BiFunction<? super K, ? super V, ? extends V>) -> V
    // qualifiers: (&[&[N], &[N, N, D, U]], &[U])
    let mut params = vec![tv("K"), bifunc(tv("K"), tv("V"), tv("V"))];
    let mut ret = Some(tv("V"));
    assert!(java_enhancements::enhance(
        db,
        map_tid,
        "computeIfPresent",
        &mut params,
        &mut ret
    ));
    assert_eq!(params[0], ref_tv("K", Nullability::NotNull));
    assert_eq!(
        params[1],
        ref_named(
            &["java", "util", "function"],
            "BiFunction",
            vec![
                ref_wild_super(ref_tv("K", Nullability::NotNull)),
                ref_wild_super(TypeRef::DefinitelyNonNull(Box::new(ref_tv(
                    "V",
                    Nullability::NotNull
                )))),
                ref_wild_extends(ref_tv("V", Nullability::Nullable)),
            ],
            Nullability::NotNull,
        )
    );
    assert_eq!(ret, Some(ref_tv("V", Nullability::Nullable)));

    // 3. Map.compute(K, BiFunction<? super K, ? super V, ? extends V>) -> V
    // qualifiers: (&[&[N], &[N, N, U, U]], &[U])
    let mut params = vec![tv("K"), bifunc(tv("K"), tv("V"), tv("V"))];
    let mut ret = Some(tv("V"));
    assert!(java_enhancements::enhance(
        db,
        map_tid,
        "compute",
        &mut params,
        &mut ret
    ));
    assert_eq!(
        params[1],
        ref_named(
            &["java", "util", "function"],
            "BiFunction",
            vec![
                ref_wild_super(ref_tv("K", Nullability::NotNull)),
                ref_wild_super(ref_tv("V", Nullability::Nullable)),
                ref_wild_extends(ref_tv("V", Nullability::Nullable)),
            ],
            Nullability::NotNull,
        )
    );
    assert_eq!(ret, Some(ref_tv("V", Nullability::Nullable)));

    // 4. Map.merge(K, V, BiFunction<? super V, ? super V, ? extends V>) -> V
    // qualifiers: (&[&[N], &[D], &[N, D, D, U]], &[U])
    let mut params = vec![tv("K"), tv("V"), bifunc(tv("V"), tv("V"), tv("V"))];
    let mut ret = Some(tv("V"));
    assert!(java_enhancements::enhance(
        db,
        map_tid,
        "merge",
        &mut params,
        &mut ret
    ));
    assert_eq!(params[0], ref_tv("K", Nullability::NotNull));
    assert_eq!(
        params[1],
        TypeRef::DefinitelyNonNull(Box::new(ref_tv("V", Nullability::NotNull)))
    );
    assert_eq!(ret, Some(ref_tv("V", Nullability::Nullable)));

    // 5. Map.putIfAbsent(K, V) -> V and Map.replace(K, V) -> V: (&[&[N], &[N]], &[U])
    for name in ["putIfAbsent", "replace"] {
        let mut params = vec![tv("K"), tv("V")];
        let mut ret = Some(tv("V"));
        assert!(java_enhancements::enhance(
            db,
            map_tid,
            name,
            &mut params,
            &mut ret
        ));
        assert_eq!(params[0], ref_tv("K", Nullability::NotNull));
        assert_eq!(params[1], ref_tv("V", Nullability::NotNull));
        assert_eq!(ret, Some(ref_tv("V", Nullability::Nullable)));
    }

    // 6. Map.replace(K, V, V) -> boolean: (&[&[N], &[N], &[N]], &[])
    let mut params = vec![tv("K"), tv("V"), tv("V")];
    let mut ret = Some(TypeRef::Primitive(ItemPrimitiveType::Boolean));
    assert!(java_enhancements::enhance(
        db,
        map_tid,
        "replace",
        &mut params,
        &mut ret
    ));
    assert_eq!(
        params,
        vec![
            ref_tv("K", Nullability::NotNull),
            ref_tv("V", Nullability::NotNull),
            ref_tv("V", Nullability::NotNull),
        ]
    );
    assert_eq!(ret, Some(TypeRef::Primitive(ItemPrimitiveType::Boolean)));

    // 7. Map.replaceAll(BiFunction<? super K, ? super V, ? extends V>)
    let mut params = vec![bifunc(tv("K"), tv("V"), tv("V"))];
    let mut ret = None;
    assert!(java_enhancements::enhance(
        db,
        map_tid,
        "replaceAll",
        &mut params,
        &mut ret
    ));
    assert_eq!(
        params[0],
        ref_named(
            &["java", "util", "function"],
            "BiFunction",
            vec![
                ref_wild_super(ref_tv("K", Nullability::NotNull)),
                ref_wild_super(ref_tv("V", Nullability::NotNull)),
                ref_wild_extends(ref_tv("V", Nullability::NotNull)),
            ],
            Nullability::NotNull,
        )
    );

    // 8. Map.forEach(BiConsumer<? super K, ? super V>)
    let mut params = vec![bicons(tv("K"), tv("V"))];
    let mut ret = None;
    assert!(java_enhancements::enhance(
        db,
        map_tid,
        "forEach",
        &mut params,
        &mut ret
    ));
    assert_eq!(
        params[0],
        ref_named(
            &["java", "util", "function"],
            "BiConsumer",
            vec![
                ref_wild_super(ref_tv("K", Nullability::NotNull)),
                ref_wild_super(ref_tv("V", Nullability::NotNull)),
            ],
            Nullability::NotNull,
        )
    );
}

#[test]
fn java_enhancements_covers_collection_iterable_iterator_list_functions_and_optional() {
    let tdb = TestDb::new();
    let db = tdb.db();
    let tid = |pkg: &str, name: &str| {
        TypeId::new(
            db,
            DeclOrigin::Bytecode,
            FqName::from_segments(pkg, &[name]),
        )
    };
    let tv = |n: &str| ref_tv(n, Nullability::Unknown);

    // Collection.stream / parallelStream -> Stream<E> ([N, N])
    let coll = tid("java.util", "Collection");
    for name in ["stream", "parallelStream"] {
        let mut params = vec![];
        let mut ret = Some(ref_named(
            &["java", "util", "stream"],
            "Stream",
            vec![tv("E")],
            Nullability::Unknown,
        ));
        assert!(java_enhancements::enhance(
            db,
            coll,
            name,
            &mut params,
            &mut ret
        ));
        assert_eq!(
            ret,
            Some(ref_named(
                &["java", "util", "stream"],
                "Stream",
                vec![ref_tv("E", Nullability::NotNull)],
                Nullability::NotNull,
            ))
        );
    }

    // Collection.spliterator -> Spliterator<E!> ([N, P]) vs Iterable.spliterator -> Spliterator<E> ([N, N])
    let mut params = vec![];
    let mut coll_split = Some(ref_named(
        &["java", "util"],
        "Spliterator",
        vec![tv("E")],
        Nullability::Unknown,
    ));
    assert!(java_enhancements::enhance(
        db,
        coll,
        "spliterator",
        &mut params,
        &mut coll_split
    ));
    assert_eq!(
        coll_split,
        Some(ref_named(
            &["java", "util"],
            "Spliterator",
            vec![ref_tv("E", Nullability::Unknown)],
            Nullability::NotNull,
        ))
    );

    let iterable = tid("java.lang", "Iterable");
    let mut iter_split = Some(ref_named(
        &["java", "util"],
        "Spliterator",
        vec![tv("T")],
        Nullability::Unknown,
    ));
    assert!(java_enhancements::enhance(
        db,
        iterable,
        "spliterator",
        &mut [],
        &mut iter_split
    ));
    assert_eq!(
        iter_split,
        Some(ref_named(
            &["java", "util"],
            "Spliterator",
            vec![ref_tv("T", Nullability::NotNull)],
            Nullability::NotNull,
        ))
    );

    // Collection.removeIf, Iterator.forEachRemaining, List.replaceAll
    for (owner, name, arg_cls) in [
        (coll, "removeIf", "Predicate"),
        (tid("java.util", "Iterator"), "forEachRemaining", "Consumer"),
        (tid("java.util", "List"), "replaceAll", "UnaryOperator"),
    ] {
        let mut params = vec![ref_named(
            &["java", "util", "function"],
            arg_cls,
            vec![ref_wild_super(tv("E"))],
            Nullability::Unknown,
        )];
        let mut ret = None;
        assert!(java_enhancements::enhance(
            db,
            owner,
            name,
            &mut params,
            &mut ret
        ));
        assert_eq!(
            params[0],
            ref_named(
                &["java", "util", "function"],
                arg_cls,
                vec![ref_wild_super(ref_tv("E", Nullability::NotNull))],
                Nullability::NotNull,
            )
        );
    }

    // List.addFirst / addLast / removeFirst / removeLast
    let list = tid("java.util", "List");
    for name in ["addFirst", "addLast"] {
        let mut params = vec![tv("E")];
        let mut ret = None;
        assert!(java_enhancements::enhance(
            db,
            list,
            name,
            &mut params,
            &mut ret
        ));
        assert_eq!(params[0], ref_tv("E", Nullability::NotNull));
    }
    for name in ["removeFirst", "removeLast"] {
        let mut ret = Some(tv("E"));
        assert!(java_enhancements::enhance(
            db,
            list,
            name,
            &mut [],
            &mut ret
        ));
        assert_eq!(ret, Some(ref_tv("E", Nullability::NotNull)));
    }

    // java.util.function.* (Function, BiFunction, Consumer, BiConsumer, Predicate, BiPredicate, Supplier)
    let fn_cases: &[(&str, &str, usize, bool)] = &[
        ("Function", "apply", 1, true),
        ("BiFunction", "apply", 2, true),
        ("Consumer", "accept", 1, false),
        ("BiConsumer", "accept", 2, false),
        ("Predicate", "test", 1, false),
        ("BiPredicate", "test", 2, false),
        ("Supplier", "get", 0, true),
    ];
    for &(cls, method, arity, enhances_ret) in fn_cases {
        let owner = tid("java.util.function", cls);
        let mut params: Vec<TypeRef> = (0..arity)
            .map(|i| tv(if i == 0 { "T" } else { "U" }))
            .collect();
        let mut ret = enhances_ret.then(|| tv("R"));
        assert!(java_enhancements::enhance(
            db,
            owner,
            method,
            &mut params,
            &mut ret
        ));
        for p in &params {
            assert!(matches!(
                p,
                TypeRef::TypeVariable {
                    nullable: Nullability::NotNull,
                    ..
                }
            ));
        }
        if enhances_ret {
            assert_eq!(ret, Some(ref_tv("R", Nullability::NotNull)));
        }
    }

    // Optional: of, ofNullable, empty, get
    let opt = tid("java.util", "Optional");
    let opt_of_t = || {
        ref_named(
            &["java", "util"],
            "Optional",
            vec![tv("T")],
            Nullability::Unknown,
        )
    };
    let dnn_t = || TypeRef::DefinitelyNonNull(Box::new(ref_tv("T", Nullability::NotNull)));

    let mut params = vec![tv("T")];
    let mut ret = Some(opt_of_t());
    assert!(java_enhancements::enhance(
        db,
        opt,
        "of",
        &mut params,
        &mut ret
    ));
    assert_eq!(params[0], dnn_t());
    assert_eq!(
        ret,
        Some(ref_named(
            &["java", "util"],
            "Optional",
            vec![dnn_t()],
            Nullability::NotNull
        ))
    );

    let mut params = vec![tv("T")];
    let mut ret = Some(opt_of_t());
    assert!(java_enhancements::enhance(
        db,
        opt,
        "ofNullable",
        &mut params,
        &mut ret
    ));
    assert_eq!(params[0], ref_tv("T", Nullability::Nullable));
    assert_eq!(
        ret,
        Some(ref_named(
            &["java", "util"],
            "Optional",
            vec![dnn_t()],
            Nullability::NotNull
        ))
    );

    let mut ret = Some(opt_of_t());
    assert!(java_enhancements::enhance(
        db,
        opt,
        "empty",
        &mut [],
        &mut ret
    ));
    assert_eq!(
        ret,
        Some(ref_named(
            &["java", "util"],
            "Optional",
            vec![dnn_t()],
            Nullability::NotNull
        ))
    );

    let mut ret = Some(tv("T"));
    assert!(java_enhancements::enhance(
        db,
        opt,
        "get",
        &mut [],
        &mut ret
    ));
    assert_eq!(ret, Some(dnn_t()));
}

#[test]
fn java_enhancements_handles_negatives_arrays_annotations_dnn_rewriting_and_deep_nesting() {
    let tdb = TestDb::new();
    let db = tdb.db();
    let opt = TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::from_segments("java.util", &["Optional"]),
    );
    let map_entry = TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::from_segments("java.util", &["Map", "Entry"]),
    );
    let wrong_pkg = TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::from_segments("com.example", &["Optional"]),
    );

    // Negative cases: nested class, wrong package, wrong method, wrong arity.
    assert!(!java_enhancements::enhance(
        db,
        map_entry,
        "get",
        &mut [],
        &mut None
    ));
    assert!(!java_enhancements::enhance(
        db,
        wrong_pkg,
        "get",
        &mut [],
        &mut None
    ));
    assert!(!java_enhancements::enhance(
        db,
        opt,
        "unknownMethod",
        &mut [],
        &mut None
    ));
    assert!(!java_enhancements::enhance(
        db,
        opt,
        "of",
        &mut [],
        &mut None
    ));

    // Named type reference with DefinitelyNonNull wraps Named in DefinitelyNonNull.
    let mut params = vec![ref_named(&[], "T", vec![], Nullability::Unknown)];
    let mut ret = None;
    assert!(java_enhancements::enhance(
        db,
        opt,
        "of",
        &mut params,
        &mut ret
    ));
    assert_eq!(
        params[0],
        TypeRef::DefinitelyNonNull(Box::new(ref_named(&[], "T", vec![], Nullability::NotNull)))
    );

    // Existing DefinitelyNonNull with DefinitelyNonNull keeps wrapper; with Nullable unwraps it!
    let mut dnn_keep = vec![TypeRef::DefinitelyNonNull(Box::new(ref_tv(
        "T",
        Nullability::Unknown,
    )))];
    assert!(java_enhancements::enhance(
        db,
        opt,
        "of",
        &mut dnn_keep,
        &mut None
    ));
    assert_eq!(
        dnn_keep[0],
        TypeRef::DefinitelyNonNull(Box::new(ref_tv("T", Nullability::NotNull)))
    );

    let mut dnn_unwrap = vec![TypeRef::DefinitelyNonNull(Box::new(ref_tv(
        "T",
        Nullability::NotNull,
    )))];
    assert!(java_enhancements::enhance(
        db,
        opt,
        "ofNullable",
        &mut dnn_unwrap,
        &mut None
    ));
    assert_eq!(dnn_unwrap[0], ref_tv("T", Nullability::Nullable));

    // Annotated & Array & unbounded Wildcard handling.
    let coll = TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::from_segments("java.util", &["Collection"]),
    );
    let mut arr_ret = Some(ref_annotated(
        "Ann",
        ref_array(ref_tv("E", Nullability::Unknown), Nullability::Unknown),
    ));
    assert!(java_enhancements::enhance(
        db,
        coll,
        "stream",
        &mut [],
        &mut arr_ret
    ));
    assert_eq!(
        arr_ret,
        Some(ref_annotated(
            "Ann",
            ref_array(ref_tv("E", Nullability::NotNull), Nullability::NotNull),
        ))
    );

    let mut wild_ret = Some(ref_named(
        &["java", "util", "stream"],
        "Stream",
        vec![ref_wild_star()],
        Nullability::Unknown,
    ));
    assert!(java_enhancements::enhance(
        db,
        coll,
        "stream",
        &mut [],
        &mut wild_ret
    ));
    assert_eq!(
        wild_ret,
        Some(ref_named(
            &["java", "util", "stream"],
            "Stream",
            vec![ref_wild_star()],
            Nullability::NotNull,
        ))
    );

    // Deeply nested wildcards (> MAX_DEPTH = 64) terminate safely without overflowing the stack.
    let mut deep = ref_tv("T", Nullability::Unknown);
    for _ in 0..80 {
        deep = ref_wild_extends(deep);
    }
    let mut deep_params = vec![deep];
    assert!(java_enhancements::enhance(
        db,
        opt,
        "ofNullable",
        &mut deep_params,
        &mut None
    ));
}
