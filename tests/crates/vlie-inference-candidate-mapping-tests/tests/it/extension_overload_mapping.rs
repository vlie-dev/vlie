// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_inference_candidate_mapping::extension_overload_mapping`.

use vlie_core::FileId;
use vlie_declaration_index::source_facade;
use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::{FunctionLoc, MemberId};
use vlie_inference_candidate_mapping::extension_overload_mapping::{
    ExtensionOverload, extensions_accepting, overload, takes_value,
};
use vlie_inference_overload_applicability::receiver_reachability::Reached;
use vlie_inference_receiver_lookup::extension_declarations::ExtensionKind;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TestDb;
use vlie_type_model::{Nullability, Type, TypeArg};

use crate::common::{
    add_kotlin_stdlib_stubs, applied_ty, context_for, fn_ty, member_index_named, resolve_class,
};

#[test]
fn extensions_accepting_returns_all_false_for_unknown_file_id() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         fun String.ext(): Int = 1\n",
    );
    db.seal_workspace();
    let d = db.db();
    let facade = source_facade(d, sf).expect("facade");
    let ext_idx = member_index_named(d, facade, "ext");
    let string_tid = resolve_class(d, "kotlin", "String");
    let string_ty = applied_ty(d, string_tid, &[], Nullability::NotNull);
    let bogus_func = FunctionLoc::of_member(d, FileId::new(9999), ItemLoc::top_level(0), 0);

    let out = extensions_accepting(
        d,
        bogus_func,
        string_ty,
        &[
            (MemberId::new(facade, ext_idx), ExtensionKind::Function),
            (MemberId::new(facade, ext_idx), ExtensionKind::Property),
        ],
    );
    assert_eq!(out, vec![false, false]);
    assert!(extensions_accepting(d, bogus_func, string_ty, &[]).is_empty());
}

#[test]
fn extensions_accepting_matches_functions_and_properties_in_order() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         open class Base\n\
         class Sub : Base()\n\
         fun Base.onBase(): Int = 1\n\
         fun Int.onInt(): Int = 2\n\
         val Base.baseProp: Int get() = 3\n\
         val Int.intProp: Int get() = 4\n\
         fun plain(): Int = 5\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let facade = source_facade(d, sf).expect("facade");
    let sub_tid = resolve_class(d, "p", "Sub");
    let sub_ty = applied_ty(d, sub_tid, &[], Nullability::NotNull);
    let caller = FunctionLoc::of_member(d, sf.file_id(d), ItemLoc::top_level(7), 0);

    let on_base = MemberId::new(facade, member_index_named(d, facade, "onBase"));
    let on_int = MemberId::new(facade, member_index_named(d, facade, "onInt"));
    let base_prop = MemberId::new(facade, member_index_named(d, facade, "baseProp"));
    let int_prop = MemberId::new(facade, member_index_named(d, facade, "intProp"));
    let plain = MemberId::new(facade, member_index_named(d, facade, "plain"));

    let results = extensions_accepting(
        d,
        caller,
        sub_ty,
        &[
            (on_base, ExtensionKind::Function),
            (on_int, ExtensionKind::Function),
            (base_prop, ExtensionKind::Property),
            (int_prop, ExtensionKind::Property),
            (plain, ExtensionKind::Function),
            (plain, ExtensionKind::Property),
        ],
    );
    assert_eq!(results, vec![true, false, true, false, false, false]);
}

#[test]
fn extensions_accepting_enforces_receiver_nullability_and_platform_flexibility() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         fun String.nonNullFn(): Int = 1\n\
         fun String?.nullableFn(): Int = 2\n\
         val String.nonNullProp: Int get() = 3\n\
         val String?.nullableProp: Int get() = 4\n\
         fun <T> T.unbounded(): Int = 5\n\
         fun <T : Any> T.nonNullBound(): Int = 6\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let facade = source_facade(d, sf).expect("facade");
    let string_tid = resolve_class(d, "kotlin", "String");
    let caller = FunctionLoc::of_member(d, sf.file_id(d), ItemLoc::top_level(6), 0);

    let exts = [
        (
            MemberId::new(facade, member_index_named(d, facade, "nonNullFn")),
            ExtensionKind::Function,
        ),
        (
            MemberId::new(facade, member_index_named(d, facade, "nullableFn")),
            ExtensionKind::Function,
        ),
        (
            MemberId::new(facade, member_index_named(d, facade, "nonNullProp")),
            ExtensionKind::Property,
        ),
        (
            MemberId::new(facade, member_index_named(d, facade, "nullableProp")),
            ExtensionKind::Property,
        ),
        (
            MemberId::new(facade, member_index_named(d, facade, "unbounded")),
            ExtensionKind::Function,
        ),
        (
            MemberId::new(facade, member_index_named(d, facade, "nonNullBound")),
            ExtensionKind::Function,
        ),
    ];

    let non_null_str = applied_ty(d, string_tid, &[], Nullability::NotNull);
    assert_eq!(
        extensions_accepting(d, caller, non_null_str, &exts),
        vec![true, true, true, true, true, true]
    );

    let nullable_str = applied_ty(d, string_tid, &[], Nullability::Nullable);
    assert_eq!(
        extensions_accepting(d, caller, nullable_str, &exts),
        vec![false, true, false, true, true, false]
    );

    let platform_str = applied_ty(d, string_tid, &[], Nullability::Unknown);
    assert_eq!(
        extensions_accepting(d, caller, platform_str, &exts),
        vec![true, true, true, true, true, true]
    );
}

#[test]
fn extensions_accepting_checks_generic_receiver_bounds_on_functions_and_properties() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Box<T>\n\
         fun <T : Number> Box<T>.numFn(): Int = 1\n\
         val <T : Number> Box<T>.numProp: Int get() = 2\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let facade = source_facade(d, sf).expect("facade");
    let box_tid = resolve_class(d, "p", "Box");
    let int_tid = resolve_class(d, "kotlin", "Int");
    let string_tid = resolve_class(d, "kotlin", "String");
    let caller = FunctionLoc::of_member(d, sf.file_id(d), ItemLoc::top_level(3), 0);

    let exts = [
        (
            MemberId::new(facade, member_index_named(d, facade, "numFn")),
            ExtensionKind::Function,
        ),
        (
            MemberId::new(facade, member_index_named(d, facade, "numProp")),
            ExtensionKind::Property,
        ),
    ];

    let int_ty = applied_ty(d, int_tid, &[], Nullability::NotNull);
    let str_ty = applied_ty(d, string_tid, &[], Nullability::NotNull);
    let num_box = applied_ty(
        d,
        box_tid,
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );
    let str_box = applied_ty(
        d,
        box_tid,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );

    assert_eq!(
        extensions_accepting(d, caller, num_box, &exts),
        vec![true, true]
    );
    assert_eq!(
        extensions_accepting(d, caller, str_box, &exts),
        vec![false, false]
    );
}

#[test]
fn overload_maps_top_level_facade_non_generic_and_generic_extensions() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Box<T>\n\
         fun String.plainExt(): Int = 1\n\
         fun <T> Box<T>.unwrap(): T = null!!\n\
         fun <T, R> Box<T>.transform(): R = null!!\n\
         fun <R> Box<Int>.produce(): R = null!!\n\
         fun notAnExtension(): Int = 0\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let facade = source_facade(d, sf).expect("facade");
    let box_tid = resolve_class(d, "p", "Box");
    let string_tid = resolve_class(d, "kotlin", "String");
    let int_tid = resolve_class(d, "kotlin", "Int");
    let ctx = context_for(d, sf, 6, 0);

    let str_ty = applied_ty(d, string_tid, &[], Nullability::NotNull);
    let int_ty = applied_ty(d, int_tid, &[], Nullability::NotNull);
    let str_box = applied_ty(
        d,
        box_tid,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let int_box = applied_ty(
        d,
        box_tid,
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );

    let plain_ext = MemberId::new(facade, member_index_named(d, facade, "plainExt"));
    let plain_ov = overload(&ctx, plain_ext, str_ty).expect("plainExt accepts String");
    assert_eq!(
        plain_ov,
        ExtensionOverload {
            member: plain_ext,
            receiver_type_args: Box::new([]),
        }
    );
    assert_eq!(plain_ov.clone(), plain_ov);
    assert!(!format!("{plain_ov:?}").is_empty());
    assert!(overload(&ctx, plain_ext, int_ty).is_none());

    let unwrap = MemberId::new(facade, member_index_named(d, facade, "unwrap"));
    let unwrap_ov = overload(&ctx, unwrap, str_box).expect("unwrap accepts Box<String>");
    assert_eq!(unwrap_ov.member, unwrap);
    assert_eq!(unwrap_ov.receiver_type_args.as_ref(), &[Some(str_ty)]);

    let transform = MemberId::new(facade, member_index_named(d, facade, "transform"));
    let transform_ov = overload(&ctx, transform, int_box).expect("transform accepts Box<Int>");
    assert_eq!(
        transform_ov.receiver_type_args.as_ref(),
        &[Some(int_ty), None]
    );

    let produce = MemberId::new(facade, member_index_named(d, facade, "produce"));
    let produce_ov = overload(&ctx, produce, int_box).expect("produce accepts Box<Int>");
    assert_eq!(produce_ov.receiver_type_args.as_ref(), &[None]);
    assert!(overload(&ctx, produce, str_box).is_none());

    let not_ext = MemberId::new(facade, member_index_named(d, facade, "notAnExtension"));
    assert!(overload(&ctx, not_ext, str_ty).is_none());
}

#[test]
fn overload_handles_member_extensions_and_error_receiver_types() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Pair<A, B>\n\
         class Host {\n\
             fun <A, B> Pair<A, B>.swap(): Pair<B, A> = null!!\n\
             fun <T : Number> Pair<T, T>.sum(): Int = 0\n\
             fun <T, U> UnknownBox<T>.broken(): Int = 0\n\
             fun regular(x: Int): Int = x\n\
         }\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let pair_tid = resolve_class(d, "p", "Pair");
    let host = resolve_class(d, "p", "Host");
    let int_tid = resolve_class(d, "kotlin", "Int");
    let string_tid = resolve_class(d, "kotlin", "String");
    let ctx = context_for(d, sf, 2, 0);

    let int_ty = applied_ty(d, int_tid, &[], Nullability::NotNull);
    let str_ty = applied_ty(d, string_tid, &[], Nullability::NotNull);
    let pair_is = applied_ty(
        d,
        pair_tid,
        &[TypeArg::Invariant(int_ty), TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let pair_ii = applied_ty(
        d,
        pair_tid,
        &[TypeArg::Invariant(int_ty), TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );

    let swap = MemberId::new(host, member_index_named(d, host, "swap"));
    let swap_ov = overload(&ctx, swap, pair_is).expect("member swap accepts Pair<Int, String>");
    assert_eq!(
        swap_ov.receiver_type_args.as_ref(),
        &[Some(int_ty), Some(str_ty)]
    );

    let sum = MemberId::new(host, member_index_named(d, host, "sum"));
    assert!(overload(&ctx, sum, pair_ii).is_some());
    assert!(overload(&ctx, sum, pair_is).is_none());

    let broken = MemberId::new(host, member_index_named(d, host, "broken"));
    let broken_ov = overload(&ctx, broken, str_ty)
        .expect("extension with error formal receiver accepts any receiver");
    assert_eq!(broken_ov.receiver_type_args.as_ref(), &[None, None]);

    let regular = MemberId::new(host, member_index_named(d, host, "regular"));
    assert!(overload(&ctx, regular, int_ty).is_none());
}

#[test]
fn overload_enforces_nullable_receiver_rejection_and_acceptance() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         fun String.strict(): Int = 1\n\
         fun String?.lenient(): Int = 2\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let facade = source_facade(d, sf).expect("facade");
    let string_tid = resolve_class(d, "kotlin", "String");
    let ctx = context_for(d, sf, 2, 0);

    let nullable_str = applied_ty(d, string_tid, &[], Nullability::Nullable);
    let strict = MemberId::new(facade, member_index_named(d, facade, "strict"));
    let lenient = MemberId::new(facade, member_index_named(d, facade, "lenient"));

    assert!(overload(&ctx, strict, nullable_str).is_none());
    let ov = overload(&ctx, lenient, nullable_str).expect("lenient accepts String?");
    assert_eq!(ov.member, lenient);
    assert!(ov.receiver_type_args.is_empty());
}

#[test]
fn takes_value_fast_path_for_non_null_and_platform_applied_receivers() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         fun Int.onlyInt(): Int = 1\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let facade = source_facade(d, sf).expect("facade");
    let string_tid = resolve_class(d, "kotlin", "String");
    let ctx = context_for(d, sf, 1, 0);
    let only_int = Reached::declared(ResolvedName::Member {
        owner: facade,
        member_index: member_index_named(d, facade, "onlyInt"),
    });

    let non_null_str = applied_ty(d, string_tid, &[], Nullability::NotNull);
    let platform_str = applied_ty(d, string_tid, &[], Nullability::Unknown);
    assert!(takes_value(&ctx, &only_int, non_null_str));
    assert!(takes_value(&ctx, &only_int, platform_str));
}

#[test]
fn takes_value_checks_nullable_applied_receivers_and_dispatched_generic_owners() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         fun String.nonNullExt(): Int = 1\n\
         fun String?.nullableExt(): Int = 2\n\
         fun <T> T.anyExt(): Int = 3\n\
         fun <T : Any> T.nonNullGenericExt(): Int = 4\n\
         class Host<T> {\n\
             fun T.memberExt(): Int = 5\n\
         }\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let facade = source_facade(d, sf).expect("facade");
    let host = resolve_class(d, "p", "Host");
    let string_tid = resolve_class(d, "kotlin", "String");
    let ctx = context_for(d, sf, 5, 0);

    let non_null_str = applied_ty(d, string_tid, &[], Nullability::NotNull);
    let nullable_str = applied_ty(d, string_tid, &[], Nullability::Nullable);

    let non_null_ext = Reached::declared(ResolvedName::Member {
        owner: facade,
        member_index: member_index_named(d, facade, "nonNullExt"),
    });
    let nullable_ext = Reached::declared(ResolvedName::Member {
        owner: facade,
        member_index: member_index_named(d, facade, "nullableExt"),
    });
    let any_ext = Reached::declared(ResolvedName::Member {
        owner: facade,
        member_index: member_index_named(d, facade, "anyExt"),
    });
    let non_null_gen = Reached::declared(ResolvedName::Member {
        owner: facade,
        member_index: member_index_named(d, facade, "nonNullGenericExt"),
    });

    assert!(!takes_value(&ctx, &non_null_ext, nullable_str));
    assert!(takes_value(&ctx, &nullable_ext, nullable_str));
    assert!(takes_value(&ctx, &any_ext, nullable_str));
    assert!(!takes_value(&ctx, &non_null_gen, nullable_str));

    let member_ext = ResolvedName::Member {
        owner: host,
        member_index: member_index_named(d, host, "memberExt"),
    };
    let host_nullable = applied_ty(
        d,
        host,
        &[TypeArg::Invariant(nullable_str)],
        Nullability::NotNull,
    );
    let host_non_null = applied_ty(
        d,
        host,
        &[TypeArg::Invariant(non_null_str)],
        Nullability::NotNull,
    );
    let reached_nullable = Reached::through(&ctx, member_ext.clone(), host_nullable);
    let reached_non_null = Reached::through(&ctx, member_ext, host_non_null);

    assert!(takes_value(&ctx, &reached_nullable, nullable_str));
    assert!(!takes_value(&ctx, &reached_non_null, nullable_str));
}

#[test]
fn takes_value_checks_non_applied_receivers_and_fallback_paths() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         fun (() -> Int).onIntFn(): Int = 1\n\
         fun (() -> String).onStrFn(): Int = 2\n\
         fun <T> T.onAny(): Int = 3\n\
         fun plain(): Int = 4\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let facade = source_facade(d, sf).expect("facade");
    let int_tid = resolve_class(d, "kotlin", "Int");
    let string_tid = resolve_class(d, "kotlin", "String");
    let ctx = context_for(d, sf, 4, 0);

    let int_ty = applied_ty(d, int_tid, &[], Nullability::NotNull);
    let int_fn_ty = fn_ty(d, None, &[], int_ty, false);
    let nullable_str = applied_ty(d, string_tid, &[], Nullability::Nullable);

    let on_int_fn = Reached::declared(ResolvedName::Member {
        owner: facade,
        member_index: member_index_named(d, facade, "onIntFn"),
    });
    let on_str_fn = Reached::declared(ResolvedName::Member {
        owner: facade,
        member_index: member_index_named(d, facade, "onStrFn"),
    });
    let on_any = Reached::declared(ResolvedName::Member {
        owner: facade,
        member_index: member_index_named(d, facade, "onAny"),
    });
    let plain = Reached::declared(ResolvedName::Member {
        owner: facade,
        member_index: member_index_named(d, facade, "plain"),
    });
    let err_name = Reached::declared(ResolvedName::Error);

    assert!(takes_value(&ctx, &on_int_fn, int_fn_ty));
    assert!(!takes_value(&ctx, &on_str_fn, int_fn_ty));
    assert!(takes_value(&ctx, &on_any, int_fn_ty));
    assert!(!takes_value(&ctx, &plain, nullable_str));
    assert!(!takes_value(&ctx, &plain, int_fn_ty));
    assert!(!takes_value(&ctx, &err_name, nullable_str));
    assert!(!takes_value(&ctx, &err_name, Type::new_error(d)));
}
