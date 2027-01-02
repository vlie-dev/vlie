// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated unit tests for `vlie_inference_candidate_preparation::mapped_member_projection`.

use std::collections::BTreeMap;

use vlie_core::TargetPlatform;
use vlie_inference_candidate_preparation::mapped_member_projection::java_receiver;
use vlie_salsa::{Compilation, CompilationId, FileCompilations, TestDb};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use crate::common::{
    add_java_lang_stubs, applied_ty, array_ty, context_for, fn_ty, prim_ty, resolve_class,
};

fn add_mapped_stdlib_stubs(db: &mut TestDb) {
    add_java_lang_stubs(db);
    db.add_java(
        "package java.lang;\n\
         public interface Iterable<T> {}\n",
    );
    db.add_java(
        "package java.util;\n\
         public interface Iterator<E> {}\n",
    );
    db.add_kotlin(
        "package kotlin\n\
         open class Any\n\
         class Unit\n\
         class Int : Any()\n\
         class Double : Any()\n\
         class Boolean : Any()\n\
         interface CharSequence\n\
         class String : Any(), CharSequence\n\
         open class Throwable : Any()\n",
    );
    db.add_kotlin(
        "package kotlin.collections\n\
         interface Iterable<out T>\n\
         interface MutableIterable<out T> : Iterable<T>\n\
         interface Iterator<out T>\n\
         interface MutableIterator<out T> : Iterator<T>\n\
         interface Collection<out E> : Iterable<E>\n\
         interface MutableCollection<E> : Collection<E>, MutableIterable<E>\n\
         interface List<out E> : Collection<E>\n\
         interface MutableList<E> : List<E>, MutableCollection<E>\n\
         interface Map<K, out V>\n\
         interface MutableMap<K, V> : Map<K, V>\n",
    );
}

// ── All nine mapped Kotlin types and their shown Java members ──────────────

#[test]
fn java_receiver_projects_char_sequence_and_throwable_shown_members() {
    let (mut db, sf) = TestDb::single_kotlin("fun site() {}\n");
    add_mapped_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 0, 0);

    let kt_cs = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "CharSequence"),
        &[],
        Nullability::NotNull,
    );
    let java_cs = resolve_class(ctx.db, "java.lang", "CharSequence");
    for member in ["chars", "codePoints"] {
        let projected = java_receiver(&ctx, kt_cs, member).expect(member);
        assert!(matches!(
            projected.kind(ctx.db),
            TypeKind::Applied { base, args, outer: None } if *base == java_cs && args.is_empty()
        ));
        assert_eq!(projected.nullability(ctx.db), Nullability::NotNull);
    }
    assert!(java_receiver(&ctx, kt_cs, "length").is_none());

    let kt_throwable = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Throwable"),
        &[],
        Nullability::NotNull,
    );
    let java_throwable = resolve_class(ctx.db, "java.lang", "Throwable");
    for member in [
        "addSuppressed",
        "fillInStackTrace",
        "getLocalizedMessage",
        "getStackTrace",
        "getSuppressed",
        "initCause",
        "printStackTrace",
        "setStackTrace",
    ] {
        let projected = java_receiver(&ctx, kt_throwable, member).expect(member);
        assert!(matches!(
            projected.kind(ctx.db),
            TypeKind::Applied { base, args, .. } if *base == java_throwable && args.is_empty()
        ));
    }
    assert!(java_receiver(&ctx, kt_throwable, "getMessage").is_none());
}

#[test]
fn java_receiver_projects_iterable_iterator_collection_and_mutable_collection_members() {
    let (mut db, sf) = TestDb::single_kotlin("fun site() {}\n");
    add_mapped_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 0, 0);

    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let str_arg = [TypeArg::Invariant(str_ty)];

    let kt_iterable = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin.collections", "Iterable"),
        &str_arg,
        Nullability::NotNull,
    );
    let java_iterable = resolve_class(ctx.db, "java.lang", "Iterable");
    for member in ["forEach", "spliterator"] {
        let projected = java_receiver(&ctx, kt_iterable, member).expect(member);
        assert!(matches!(
            projected.kind(ctx.db),
            TypeKind::Applied { base, args, .. }
                if *base == java_iterable && args.as_ref() == str_arg
        ));
    }
    assert!(java_receiver(&ctx, kt_iterable, "iterator").is_none());

    let kt_iterator = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin.collections", "Iterator"),
        &str_arg,
        Nullability::NotNull,
    );
    let java_iterator = resolve_class(ctx.db, "java.util", "Iterator");
    let projected_iter = java_receiver(&ctx, kt_iterator, "forEachRemaining").expect("iterator");
    assert!(matches!(
        projected_iter.kind(ctx.db),
        TypeKind::Applied { base, args, .. }
            if *base == java_iterator && args.as_ref() == str_arg
    ));
    assert!(java_receiver(&ctx, kt_iterator, "remove").is_none());

    let kt_col = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin.collections", "Collection"),
        &str_arg,
        Nullability::NotNull,
    );
    let java_col = resolve_class(ctx.db, "java.util", "Collection");
    for member in ["parallelStream", "spliterator", "stream"] {
        let projected = java_receiver(&ctx, kt_col, member).expect(member);
        assert!(matches!(
            projected.kind(ctx.db),
            TypeKind::Applied { base, args, .. } if *base == java_col && args.as_ref() == str_arg
        ));
    }
    // Mutable-only member is hidden on read-only Collection.
    assert!(java_receiver(&ctx, kt_col, "removeIf").is_none());

    let kt_mcol = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin.collections", "MutableCollection"),
        &str_arg,
        Nullability::NotNull,
    );
    let projected_rm = java_receiver(&ctx, kt_mcol, "removeIf").expect("removeIf");
    assert!(matches!(
        projected_rm.kind(ctx.db),
        TypeKind::Applied { base, args, .. } if *base == java_col && args.as_ref() == str_arg
    ));
}

#[test]
fn java_receiver_projects_mutable_list_map_and_mutable_map_and_hides_mutators_on_readonly() {
    let (mut db, sf) = TestDb::single_kotlin("fun site() {}\n");
    add_mapped_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 0, 0);

    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let int_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );

    let kt_list = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin.collections", "List"),
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let kt_mlist = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin.collections", "MutableList"),
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let java_list = resolve_class(ctx.db, "java.util", "List");
    for member in [
        "addFirst",
        "addLast",
        "removeFirst",
        "removeLast",
        "replaceAll",
    ] {
        assert!(java_receiver(&ctx, kt_list, member).is_none());
        let projected = java_receiver(&ctx, kt_mlist, member).expect(member);
        assert!(matches!(
            projected.kind(ctx.db),
            TypeKind::Applied { base, args, .. }
                if *base == java_list && args.as_ref() == [TypeArg::Invariant(str_ty)]
        ));
    }

    let map_args = [TypeArg::Invariant(str_ty), TypeArg::Invariant(int_ty)];
    let kt_map = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin.collections", "Map"),
        &map_args,
        Nullability::NotNull,
    );
    let kt_mmap = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin.collections", "MutableMap"),
        &map_args,
        Nullability::NotNull,
    );
    let java_map = resolve_class(ctx.db, "java.util", "Map");

    for member in ["forEach", "getOrDefault"] {
        let on_ro = java_receiver(&ctx, kt_map, member).expect(member);
        let on_rw = java_receiver(&ctx, kt_mmap, member).expect(member);
        assert_eq!(on_ro, on_rw);
        assert!(matches!(
            on_ro.kind(ctx.db),
            TypeKind::Applied { base, args, .. } if *base == java_map && args.as_ref() == map_args
        ));
    }
    for member in [
        "compute",
        "computeIfAbsent",
        "computeIfPresent",
        "merge",
        "putIfAbsent",
        "remove",
        "replace",
        "replaceAll",
    ] {
        assert!(java_receiver(&ctx, kt_map, member).is_none());
        let on_rw = java_receiver(&ctx, kt_mmap, member).expect(member);
        assert!(matches!(
            on_rw.kind(ctx.db),
            TypeKind::Applied { base, args, .. } if *base == java_map && args.as_ref() == map_args
        ));
    }
    assert!(java_receiver(&ctx, kt_mmap, "entrySet").is_none());
    assert!(java_receiver(&ctx, kt_mmap, "nonExistent").is_none());
}

// ── Inheritance, generic substitution, and unshown mapped types ────────────

#[test]
fn java_receiver_walks_supertypes_and_substitutes_user_subclass_type_arguments() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class StringIntMap : kotlin.collections.MutableMap<String, Int>\n\
         class KeyedMap<V> : kotlin.collections.MutableMap<String, V>\n\
         class MyError : Throwable()\n\
         fun site() {}\n",
    );
    add_mapped_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 3, 0);

    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let int_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let dbl_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Double"),
        &[],
        Nullability::NotNull,
    );
    let java_map = resolve_class(ctx.db, "java.util", "Map");
    let java_cs = resolve_class(ctx.db, "java.lang", "CharSequence");
    let java_col = resolve_class(ctx.db, "java.util", "Collection");
    let java_iter = resolve_class(ctx.db, "java.lang", "Iterable");
    let java_throwable = resolve_class(ctx.db, "java.lang", "Throwable");

    // Concrete subclass of MutableMap<String, Int>.
    let concrete = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "", "StringIntMap"),
        &[],
        Nullability::NotNull,
    );
    let proj_compute = java_receiver(&ctx, concrete, "computeIfAbsent").expect("computeIfAbsent");
    assert!(matches!(
        proj_compute.kind(ctx.db),
        TypeKind::Applied { base, args, .. }
            if *base == java_map
                && args.as_ref() == [TypeArg::Invariant(str_ty), TypeArg::Invariant(int_ty)]
    ));
    let proj_default = java_receiver(&ctx, concrete, "getOrDefault").expect("getOrDefault");
    assert_eq!(proj_default, proj_compute);

    // Generic subclass KeyedMap<Double> -> java.util.Map<String, Double>.
    let keyed = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "", "KeyedMap"),
        &[TypeArg::Invariant(dbl_ty)],
        Nullability::NotNull,
    );
    let proj_keyed = java_receiver(&ctx, keyed, "merge").expect("merge on KeyedMap<Double>");
    assert!(matches!(
        proj_keyed.kind(ctx.db),
        TypeKind::Applied { base, args, .. }
            if *base == java_map
                && args.as_ref() == [TypeArg::Invariant(str_ty), TypeArg::Invariant(dbl_ty)]
    ));

    // kotlin.String inherits CharSequence (shows chars/codePoints) but hides String.getBytes.
    let proj_chars = java_receiver(&ctx, str_ty, "chars").expect("String.chars");
    assert!(matches!(proj_chars.kind(ctx.db), TypeKind::Applied { base, .. } if *base == java_cs));
    assert!(java_receiver(&ctx, str_ty, "getBytes").is_none());

    // MutableList inherits Collection.stream and Iterable.forEach.
    let mlist = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin.collections", "MutableList"),
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );
    let proj_stream = java_receiver(&ctx, mlist, "stream").expect("MutableList.stream");
    assert!(
        matches!(proj_stream.kind(ctx.db), TypeKind::Applied { base, .. } if *base == java_col)
    );
    let proj_foreach = java_receiver(&ctx, mlist, "forEach").expect("MutableList.forEach");
    assert!(
        matches!(proj_foreach.kind(ctx.db), TypeKind::Applied { base, .. } if *base == java_iter)
    );

    // User subclass of Throwable.
    let my_err = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "", "MyError"),
        &[],
        Nullability::NotNull,
    );
    let proj_err = java_receiver(&ctx, my_err, "printStackTrace").expect("MyError.printStackTrace");
    assert!(
        matches!(proj_err.kind(ctx.db), TypeKind::Applied { base, .. } if *base == java_throwable)
    );
}

// ── Nullability, variance, compound types, and platform/language guards ────

#[test]
fn java_receiver_preserves_receiver_nullability_and_type_argument_projections() {
    let (mut db, sf) = TestDb::single_kotlin("fun site() {}\n");
    add_mapped_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 0, 0);

    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let mmap_id = resolve_class(ctx.db, "kotlin.collections", "MutableMap");
    let mlist_id = resolve_class(ctx.db, "kotlin.collections", "MutableList");
    let java_map = resolve_class(ctx.db, "java.util", "Map");
    let java_list = resolve_class(ctx.db, "java.util", "List");

    for nullability in [
        Nullability::NotNull,
        Nullability::Nullable,
        Nullability::Unknown,
    ] {
        let recv = applied_ty(
            ctx.db,
            mmap_id,
            &[TypeArg::Invariant(str_ty), TypeArg::Covariant(str_ty)],
            nullability,
        );
        let projected = java_receiver(&ctx, recv, "computeIfAbsent").expect("projected map");
        assert_eq!(projected.nullability(ctx.db), nullability);
        assert!(matches!(
            projected.kind(ctx.db),
            TypeKind::Applied { base, args, .. }
                if *base == java_map
                    && args.as_ref() == [TypeArg::Invariant(str_ty), TypeArg::Covariant(str_ty)]
        ));
    }

    let star_list = applied_ty(ctx.db, mlist_id, &[TypeArg::Star], Nullability::Nullable);
    let proj_star = java_receiver(&ctx, star_list, "replaceAll").expect("star list");
    assert_eq!(proj_star.nullability(ctx.db), Nullability::Nullable);
    assert!(matches!(
        proj_star.kind(ctx.db),
        TypeKind::Applied { base, args, .. } if *base == java_list && args.as_ref() == [TypeArg::Star]
    ));
}

#[test]
fn java_receiver_handles_intersection_flexible_type_param_and_non_applied_receivers() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Plain\n\
         class Holder<T : kotlin.collections.MutableList<String>> {\n\
             fun site() {}\n\
         }\n",
    );
    add_mapped_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 1, 0);

    let holder_id = resolve_class(ctx.db, "", "Holder");
    let plain_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "", "Plain"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let mlist_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin.collections", "MutableList"),
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let java_list = resolve_class(ctx.db, "java.util", "List");

    // Bounded type parameter `T : MutableList<String>`.
    let tp_ty = Type::new(
        ctx.db,
        TypeKind::TypeParam {
            owner: holder_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let proj_tp = java_receiver(&ctx, tp_ty, "addFirst").expect("type param bound");
    assert!(matches!(proj_tp.kind(ctx.db), TypeKind::Applied { base, .. } if *base == java_list));

    // Intersection `[Plain, MutableList<String>]`.
    let inter = Type::new(
        ctx.db,
        TypeKind::Intersection(Box::new([plain_ty, mlist_ty])),
        Nullability::NotNull,
    );
    let proj_inter = java_receiver(&ctx, inter, "removeLast").expect("intersection");
    assert!(
        matches!(proj_inter.kind(ctx.db), TypeKind::Applied { base, .. } if *base == java_list)
    );

    // Flexible platform type `MutableList<String>!`.
    let flex = Type::new(
        ctx.db,
        TypeKind::Flexible {
            lower: mlist_ty,
            upper: mlist_ty.with_top_nullability(ctx.db, Nullability::Nullable),
        },
        Nullability::Unknown,
    );
    let proj_flex = java_receiver(&ctx, flex, "addLast").expect("flexible");
    assert!(matches!(proj_flex.kind(ctx.db), TypeKind::Applied { base, .. } if *base == java_list));

    // Non-applied types yield None.
    assert!(java_receiver(&ctx, Type::new_error(ctx.db), "forEach").is_none());
    assert!(java_receiver(&ctx, prim_ty(ctx.db, PrimitiveType::Int), "forEach").is_none());
    assert!(java_receiver(&ctx, array_ty(ctx.db, str_ty), "forEach").is_none());
    assert!(java_receiver(&ctx, fn_ty(ctx.db, None, &[], str_ty, false), "forEach").is_none());
    assert!(java_receiver(&ctx, plain_ty, "forEach").is_none());
}

#[test]
fn java_receiver_returns_none_in_java_context_and_on_non_jvm_kotlin_platforms() {
    // Java compilation context always returns None.
    let (mut jdb, jsf) = TestDb::single_java("class Use { void m() {} }\n");
    add_mapped_stdlib_stubs(&mut jdb);
    jdb.seal_workspace();
    let jctx = context_for(jdb.db(), jsf, 0, 0);
    let str_ty = applied_ty(
        jctx.db,
        resolve_class(jctx.db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let kt_mmap = applied_ty(
        jctx.db,
        resolve_class(jctx.db, "kotlin.collections", "MutableMap"),
        &[TypeArg::Invariant(str_ty), TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    assert!(java_receiver(&jctx, kt_mmap, "computeIfAbsent").is_none());

    // Non-JVM Kotlin platforms (Js, Native, Wasm, Common) return None.
    for platform in [
        TargetPlatform::Js,
        TargetPlatform::Native,
        TargetPlatform::Wasm,
        TargetPlatform::Common,
    ] {
        let mut db = TestDb::new();
        let (sf, file_id) = db.add_kotlin("fun site() {}\n");
        add_mapped_stdlib_stubs(&mut db);
        let comp_id = CompilationId {
            module: "m".into(),
            name: "target".into(),
        };
        let table = FileCompilations::new(
            db.db(),
            BTreeMap::from([(file_id, comp_id.clone())]),
            BTreeMap::from([(
                comp_id,
                Compilation {
                    target_platform: platform,
                    ..Compilation::default()
                },
            )]),
        );
        db.db_mut().set_file_compilations(table);
        db.seal_workspace();

        let ctx = context_for(db.db(), sf, 0, 0);
        let s = applied_ty(
            ctx.db,
            resolve_class(ctx.db, "kotlin", "String"),
            &[],
            Nullability::NotNull,
        );
        let mmap = applied_ty(
            ctx.db,
            resolve_class(ctx.db, "kotlin.collections", "MutableMap"),
            &[TypeArg::Invariant(s), TypeArg::Invariant(s)],
            Nullability::NotNull,
        );
        assert!(
            java_receiver(&ctx, mmap, "computeIfAbsent").is_none(),
            "expected None on platform {platform:?}",
        );
    }
}
