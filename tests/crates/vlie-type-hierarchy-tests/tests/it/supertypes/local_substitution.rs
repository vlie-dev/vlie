// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Regression tests for deep, shared-DAG, and capture-sibling owner
//! substitution in `vlie_type_hierarchy::supertypes`.

use super::*;
use vlie_type_model::{CaptureBounds, CaptureSite, WarningEnhancementOrigin};

#[test]
fn local_supertypes_substitutes_deeply_nested_type_args_past_64_levels() {
    const DEPTH: usize = 75;
    let mut db = TestDb::new();
    let _ = db.add_java(
        "package java.lang;\n\
         public class Object {}\n\
         public final class String {}\n",
    );
    let nested_wrap = format!("{}T{}", "Wrap<".repeat(DEPTH), ">".repeat(DEPTH));
    let nested_arr = format!("T{}", "[]".repeat(DEPTH));
    let source = format!(
        "class Wrap<X> {{}}\n\
         class Parent<T> {{}}\n\
         class Host {{\n\
             void m() {{\n\
                 class DeepWrap<T> extends Parent<{nested_wrap}> {{}}\n\
                 class DeepArr<T> extends Parent<{nested_arr}> {{}}\n\
             }}\n\
         }}\n"
    );
    let (sf, file) = db.add_java(&source);
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let string_tid = resolve_type_id(db, "java.lang", "String").unwrap();
    let string_ty = bare(db, string_tid);
    let wrap_tid = resolve_type_id(db, "", "Wrap").unwrap();
    let parent_tid = resolve_type_id(db, "", "Parent").unwrap();

    let (func, bwsm) = top_level_func(db, sf, |b| !b.local_classes.is_empty());
    let deep_wrap = find_local(db, func, &bwsm.body, "DeepWrap");
    let deep_arr = find_local(db, func, &bwsm.body, "DeepArr");

    let parent_arg = |local_tid| {
        let supers = parameterized_supertypes(
            db,
            view,
            applied(db, local_tid, vec![TypeArg::Invariant(string_ty)]),
        );
        supers
            .iter()
            .find_map(|s| match s.kind(db) {
                TypeKind::Applied { base, args, .. } if *base == parent_tid => match args.first() {
                    Some(TypeArg::Invariant(inner)) => Some(*inner),
                    other => panic!("expected Invariant arg on Parent, got {other:?}"),
                },
                _ => None,
            })
            .expect("Parent supertype")
    };

    // Unwrap 75 layers of `Wrap<...>` and verify `T` is substituted to `String`
    // at level 75 (not leaked as raw `TypeParam` past depth 64).
    let wrap_root = parent_arg(deep_wrap);
    assert!(
        !wrap_root.mentions_type_param_of(db, deep_wrap),
        "raw TypeParam T must not leak anywhere in 75-level Wrap"
    );
    let mut cur = wrap_root;
    for level in 0..DEPTH {
        match cur.kind(db) {
            TypeKind::Applied { base, args, .. } if *base == wrap_tid => match args.as_ref() {
                [TypeArg::Invariant(inner)] => cur = *inner,
                other => {
                    panic!("expected single Invariant arg at Wrap level {level}, got {other:?}")
                }
            },
            other => panic!("expected Wrap at level {level}, got {other:?}"),
        }
    }
    assert!(
        matches!(cur.kind(db), TypeKind::Applied { base, .. } if *base == string_tid),
        "expected String at Wrap leaf depth {DEPTH}, got {:?}",
        cur.kind(db)
    );

    // Unwrap 75 layers of `Array(...)` and verify `T` is substituted to `String`
    // at level 75.
    let arr_root = parent_arg(deep_arr);
    assert!(
        !arr_root.mentions_type_param_of(db, deep_arr),
        "raw TypeParam T must not leak anywhere in 75-level Array"
    );
    let mut arr_cur = arr_root;
    for level in 0..DEPTH {
        match arr_cur.kind(db) {
            TypeKind::Array(elem) => arr_cur = *elem,
            other => panic!("expected Array at level {level}, got {other:?}"),
        }
    }
    assert!(
        matches!(arr_cur.kind(db), TypeKind::Applied { base, .. } if *base == string_tid),
        "expected String at Array leaf depth {DEPTH}, got {:?}",
        arr_cur.kind(db)
    );
}

#[test]
fn local_supertypes_substitutes_shared_dag_and_capture_sibling_bounds() {
    const CHAIN_DEPTH: usize = 40;
    let mut db = TestDb::new();
    let _ = db.add_java(
        "package java.lang;\n\
         public class Object {}\n\
         public final class String {}\n",
    );
    let mut locals = String::from("class L0<T> extends Parent<T> {}\n");
    for i in 1..=CHAIN_DEPTH {
        locals.push_str(&format!(
            "class L{i}<T> extends L{}<Pair<T, T>> {{}}\n",
            i - 1
        ));
    }
    let source = format!(
        "class Pair<A, B> {{}}\n\
         class Parent<X> {{}}\n\
         class Host {{\n\
             void m() {{\n\
                 {locals}\
                 class Local<T> extends Parent<Pair<T, T>> {{}}\n\
             }}\n\
         }}\n"
    );
    let (sf, file) = db.add_java(&source);
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let string_tid = resolve_type_id(db, "java.lang", "String").unwrap();
    let string_ty = bare(db, string_tid);
    let pair_tid = resolve_type_id(db, "", "Pair").unwrap();
    let parent_tid = resolve_type_id(db, "", "Parent").unwrap();

    let (func, bwsm) = top_level_func(db, sf, |b| !b.local_classes.is_empty());
    let local_tid = find_local(db, func, &bwsm.body, "Local");
    let top_chain_tid = find_local(db, func, &bwsm.body, &format!("L{CHAIN_DEPTH}"));

    let pair_unknown = |a, b| {
        Type::new(
            db,
            TypeKind::Applied {
                base: pair_tid,
                args: Box::new([TypeArg::Invariant(a), TypeArg::Invariant(b)]),
                outer: None,
            },
            Nullability::Unknown,
        )
    };

    // 1. 40-level chained local-class diamond (`L{i}<T> extends L{i-1}<Pair<T, T>>`):
    // `Parent`'s substituted argument has 2^40 structural paths over 41 interned
    // nodes and every node mentions `T`, so without O(V) memoization and O(1)
    // `has_type_param` this would explore 2^40 paths.
    // Java source occurrences of `T` carry `Nullability::Unknown`, so the leaf
    // `String` takes the platform occurrence nullability.
    let mut expected_chain = string_ty.with_platform_occurrence(db);
    for _ in 0..CHAIN_DEPTH {
        expected_chain = pair_unknown(expected_chain, expected_chain);
    }
    let chain_supers = parameterized_supertypes(
        db,
        view,
        applied(db, top_chain_tid, vec![TypeArg::Invariant(string_ty)]),
    );
    let chain_parent_arg = chain_supers
        .iter()
        .find_map(|s| match s.kind(db) {
            TypeKind::Applied { base, args, .. } if *base == parent_tid => match args.first() {
                Some(TypeArg::Invariant(inner)) => Some(*inner),
                _ => None,
            },
            _ => None,
        })
        .expect("Parent supertype for chained diamond");
    assert_eq!(chain_parent_arg, expected_chain);
    assert!(!chain_parent_arg.mentions_type_param_of(db, top_chain_tid));

    // 2. 64-level shared diamond DAG passed as a type argument to `Local<T>`.
    let mut diamond = string_ty;
    for _ in 0..64 {
        diamond = applied(
            db,
            pair_tid,
            vec![TypeArg::Invariant(diamond), TypeArg::Invariant(diamond)],
        );
    }
    let supers = parameterized_supertypes(
        db,
        view,
        applied(db, local_tid, vec![TypeArg::Invariant(diamond)]),
    );
    let parent_arg = supers
        .iter()
        .find_map(|s| match s.kind(db) {
            TypeKind::Applied { base, args, .. } if *base == parent_tid => match args.first() {
                Some(TypeArg::Invariant(inner)) => Some(*inner),
                _ => None,
            },
            _ => None,
        })
        .expect("Parent supertype for diamond");
    let diamond_plat = diamond.with_platform_occurrence(db);
    assert_eq!(parent_arg, pair_unknown(diamond_plat, diamond_plat));

    // 3. A Captured argument carrying `siblings` and a `WarningEnhancement`
    // passes through `substitute_owner_type_args` intact without losing
    // capture self-placeholders or sibling bounds.
    let self_ph = Type::capture_self_placeholder(db, pair_tid, 0);
    let sibling_bound = applied(
        db,
        pair_tid,
        vec![TypeArg::Invariant(self_ph), TypeArg::Invariant(string_ty)],
    );
    let capture = Type::new(
        db,
        TypeKind::Captured {
            owner: pair_tid,
            index: 0,
            upper: sibling_bound,
            lower: Some(string_ty),
            site: CaptureSite::Receiver,
            siblings: Box::new([CaptureBounds {
                index: 1,
                upper: sibling_bound,
                lower: Some(string_ty),
            }]),
        },
        Nullability::NotNull,
    )
    .with_warning_enhancement(
        db,
        string_ty.or_null(db),
        WarningEnhancementOrigin::JavaAnnotation,
    );
    let cap_supers = parameterized_supertypes(
        db,
        view,
        applied(db, local_tid, vec![TypeArg::Invariant(capture)]),
    );
    let cap_parent_arg = cap_supers
        .iter()
        .find_map(|s| match s.kind(db) {
            TypeKind::Applied { base, args, .. } if *base == parent_tid => match args.first() {
                Some(TypeArg::Invariant(inner)) => Some(*inner),
                _ => None,
            },
            _ => None,
        })
        .expect("Parent supertype for captured argument");
    let capture_plat = capture.with_platform_occurrence(db);
    assert_eq!(cap_parent_arg, pair_unknown(capture_plat, capture_plat));
}
