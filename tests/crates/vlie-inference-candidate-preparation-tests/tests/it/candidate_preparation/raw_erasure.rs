// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `erased_by_raw_site` and `erased_invocation_type`.

use vlie_hir_queries::Expr;
use vlie_inference_candidate_preparation::candidate_preparation::{
    erased_by_raw_site, erased_invocation_type,
};
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{InferTy, Nullability, Type, TypeArg, TypeKind};

use super::{
    applied_ty, applied_with_outer, ctx_for_member_named, find_call_named, java_db, kotlin_db,
    make_invocation, raw_ty, resolve_nested,
};
use crate::common::{context_for, find_all_exprs_sorted, member_index_named, resolve_class};

#[test]
fn erased_by_raw_site_erases_instance_members_and_preserves_parameterized_or_static() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.List;\n\
         public class Box<T extends Number> {\n\
             public T get() { return null; }\n\
             public List<T> items() { return null; }\n\
             public <U extends CharSequence> U convert(U u) { return u; }\n\
             public static <U> U identity(U u) { return u; }\n\
             void use() {}\n\
         }\n\
         public class RawSub extends Box {\n\
             void subUse() {}\n\
         }\n",
    );
    let box_tid = resolve_class(db.db(), "p", "Box");
    let raw_sub = resolve_class(db.db(), "p", "RawSub");
    let number_tid = resolve_class(db.db(), "java.lang", "Number");
    let char_seq_tid = resolve_class(db.db(), "java.lang", "CharSequence");
    let list_tid = resolve_class(db.db(), "java.util", "List");
    let int_ty = raw_ty(db.db(), resolve_class(db.db(), "java.lang", "Integer"));

    let get_idx = member_index_named(db.db(), box_tid, "get");
    let items_idx = member_index_named(db.db(), box_tid, "items");
    let convert_idx = member_index_named(db.db(), box_tid, "convert");
    let identity_idx = member_index_named(db.db(), box_tid, "identity");

    let ctx = ctx_for_member_named(db.db(), sf, 0, box_tid, "use");
    let raw_box = raw_ty(db.db(), box_tid);
    let param_box = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );

    // No site or parameterized site -> None.
    assert!(erased_by_raw_site(&ctx, box_tid, get_idx, None).is_none());
    assert!(erased_by_raw_site(&ctx, box_tid, get_idx, Some(param_box)).is_none());

    // Static method on raw site -> None.
    assert!(erased_by_raw_site(&ctx, box_tid, identity_idx, Some(raw_box)).is_none());

    // Instance `T get()` on raw `Box` -> erased to bound `Number`.
    let erased_get =
        erased_by_raw_site(&ctx, box_tid, get_idx, Some(raw_box)).expect("raw site erases get()");
    assert!(matches!(
        erased_get.kind(db.db()),
        TypeKind::Applied { base, args, .. } if *base == number_tid && args.is_empty()
    ));

    // Instance `List<T> items()` on raw `Box` -> erased to raw `List`.
    let erased_items = erased_by_raw_site(&ctx, box_tid, items_idx, Some(raw_box))
        .expect("raw site erases items()");
    assert!(matches!(
        erased_items.kind(db.db()),
        TypeKind::Applied { base, args, .. } if *base == list_tid && args.is_empty()
    ));

    // Generic instance `<U extends CharSequence> U convert(U)` -> erased to `CharSequence`.
    let erased_convert = erased_by_raw_site(&ctx, box_tid, convert_idx, Some(raw_box))
        .expect("raw site erases generic instance method");
    assert!(matches!(
        erased_convert.kind(db.db()),
        TypeKind::Applied { base, args, .. } if *base == char_seq_tid && args.is_empty()
    ));

    // Subclass extending raw `Box` reaches `Box.get` through raw supertype -> erased to `Number`.
    let erased_sub = erased_by_raw_site(&ctx, box_tid, get_idx, Some(raw_ty(db.db(), raw_sub)))
        .expect("raw supertype erases get()");
    assert!(matches!(
        erased_sub.kind(db.db()),
        TypeKind::Applied { base, args, .. } if *base == number_tid && args.is_empty()
    ));
}

#[test]
fn erased_by_raw_site_handles_raw_enclosing_outer_of_inner_class() {
    let (db, sf) = java_db(
        "package p;\n\
         public class Outer<A> {\n\
             public class Inner {\n\
                 public A readOuter() { return null; }\n\
             }\n\
             void use() {}\n\
         }\n",
    );
    let outer = resolve_class(db.db(), "p", "Outer");
    let inner = resolve_nested(db.db(), outer, "Inner");
    let obj_tid = resolve_class(db.db(), "java.lang", "Object");
    let str_ty = raw_ty(db.db(), resolve_class(db.db(), "java.lang", "String"));
    let read_idx = member_index_named(db.db(), inner, "readOuter");

    let ctx = ctx_for_member_named(db.db(), sf, 0, outer, "use");
    let param_outer = applied_ty(
        db.db(),
        outer,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let param_inner =
        applied_with_outer(db.db(), inner, &[], Some(param_outer), Nullability::NotNull);
    let raw_inner = applied_with_outer(
        db.db(),
        inner,
        &[],
        Some(raw_ty(db.db(), outer)),
        Nullability::NotNull,
    );

    assert!(erased_by_raw_site(&ctx, inner, read_idx, Some(param_inner)).is_none());
    let erased = erased_by_raw_site(&ctx, inner, read_idx, Some(raw_inner))
        .expect("raw outer erases inner class member");
    assert!(matches!(
        erased.kind(db.db()),
        TypeKind::Applied { base, args, .. } if *base == obj_tid && args.is_empty()
    ));
}

#[test]
fn erased_invocation_type_returns_none_in_kotlin_or_for_non_member() {
    let (db_k, sf_k) = kotlin_db(
        "package p\n\
         class Box<T> {\n\
             fun get(): T = TODO()\n\
         }\n\
         fun caller(b: Box<String>) {\n\
             b.get()\n\
         }\n",
    );
    let box_k = resolve_class(db_k.db(), "p", "Box");
    let get_k = member_index_named(db_k.db(), box_k, "get");
    let ctx_k = context_for(db_k.db(), sf_k, 1, 0);
    let call_k = find_call_named(&ctx_k, "get");
    let str_k = raw_ty(db_k.db(), resolve_class(db_k.db(), "kotlin", "String"));
    assert!(
        erased_invocation_type(
            &ctx_k,
            call_k,
            &ResolvedName::Member {
                owner: box_k,
                member_index: get_k,
            },
            Some(raw_ty(db_k.db(), box_k)),
            &InferTy::Resolved(str_k),
        )
        .is_none()
    );

    let (db_j, sf_j) = java_db(
        "package p;\n\
         public class Host {\n\
             void m() {}\n\
             void use() { m(); }\n\
         }\n",
    );
    let host_j = resolve_class(db_j.db(), "p", "Host");
    let ctx_j = ctx_for_member_named(db_j.db(), sf_j, 0, host_j, "use");
    let call_j = find_call_named(&ctx_j, "m");
    let str_j = raw_ty(db_j.db(), resolve_class(db_j.db(), "java.lang", "String"));
    assert!(
        erased_invocation_type(
            &ctx_j,
            call_j,
            &ResolvedName::Type(host_j),
            None,
            &InferTy::Resolved(str_j),
        )
        .is_none()
    );
}

#[test]
fn erased_invocation_type_handles_raw_explicit_and_implicit_receivers_and_shadowing() {
    let (db, sf) = java_db(
        "package p;\n\
         public class Box<T> {\n\
             public T get() { return null; }\n\
             public <T extends Number> T shadowed() { return null; }\n\
             public static <U> U stat(U u) { return u; }\n\
         }\n\
         public class RawSub extends Box {\n\
             void run(Box rawBox, Box<String> paramBox) {\n\
                 rawBox.get();\n\
                 rawBox.shadowed();\n\
                 rawBox.stat(\"a\");\n\
                 paramBox.get();\n\
                 get();\n\
             }\n\
         }\n",
    );
    let box_tid = resolve_class(db.db(), "p", "Box");
    let raw_sub = resolve_class(db.db(), "p", "RawSub");
    let obj_tid = resolve_class(db.db(), "java.lang", "Object");
    let num_tid = resolve_class(db.db(), "java.lang", "Number");
    let str_ty = raw_ty(db.db(), resolve_class(db.db(), "java.lang", "String"));
    let raw_box = raw_ty(db.db(), box_tid);
    let param_box = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );

    let get_idx = member_index_named(db.db(), box_tid, "get");
    let shadowed_idx = member_index_named(db.db(), box_tid, "shadowed");
    let stat_idx = member_index_named(db.db(), box_tid, "stat");
    let get_name = ResolvedName::Member {
        owner: box_tid,
        member_index: get_idx,
    };
    let shadowed_name = ResolvedName::Member {
        owner: box_tid,
        member_index: shadowed_idx,
    };
    let stat_name = ResolvedName::Member {
        owner: box_tid,
        member_index: stat_idx,
    };

    let ctx = ctx_for_member_named(db.db(), sf, 1, raw_sub, "run");
    let get_calls = find_all_exprs_sorted(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == "get"),
    );
    assert_eq!(get_calls.len(), 3);
    let shadowed_call = find_call_named(&ctx, "shadowed");
    let stat_call = find_call_named(&ctx, "stat");

    // 1. Explicit raw receiver -> erases declared return `T` to `Object` (not `inferred` String).
    let erased_explicit = erased_invocation_type(
        &ctx,
        get_calls[0],
        &get_name,
        Some(raw_box),
        &InferTy::Resolved(str_ty),
    )
    .expect("raw explicit receiver erases");
    assert!(matches!(
        erased_explicit.kind(db.db()),
        TypeKind::Applied { base, args, .. } if *base == obj_tid && args.is_empty()
    ));

    // 2. Method type parameter `<T extends Number>` shadowing class `T` on raw `Box` -> `Number`.
    let erased_shadowed = erased_invocation_type(
        &ctx,
        shadowed_call,
        &shadowed_name,
        Some(raw_box),
        &InferTy::Resolved(str_ty),
    )
    .expect("shadowed method type param erases to own bound");
    assert!(matches!(
        erased_shadowed.kind(db.db()),
        TypeKind::Applied { base, args, .. } if *base == num_tid && args.is_empty()
    ));

    // 3. Static method on raw receiver without unchecked invocation -> None.
    assert!(
        erased_invocation_type(
            &ctx,
            stat_call,
            &stat_name,
            Some(raw_box),
            &InferTy::Resolved(str_ty),
        )
        .is_none()
    );

    // 4. Parameterized receiver without unchecked invocation -> None.
    assert!(
        erased_invocation_type(
            &ctx,
            get_calls[1],
            &get_name,
            Some(param_box),
            &InferTy::Resolved(str_ty),
        )
        .is_none()
    );

    // 5. Bare implicit-self call `get()` inside `class RawSub extends Box` -> erased to `Object`.
    let erased_implicit = erased_invocation_type(
        &ctx,
        get_calls[2],
        &get_name,
        None,
        &InferTy::Resolved(str_ty),
    )
    .expect("implicit receiver via raw supertype erases");
    assert!(matches!(
        erased_implicit.kind(db.db()),
        TypeKind::Applied { base, args, .. } if *base == obj_tid && args.is_empty()
    ));
}

#[test]
fn erased_invocation_type_erases_inferred_return_for_unchecked_invocation() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.List;\n\
         public class Util {\n\
             public <T> List<T> wrap(T x, List<String> l) { return null; }\n\
             public <T> T pick(T x, List<String> l) { return x; }\n\
             void use(String s, List raw) {\n\
                 wrap(s, raw);\n\
                 pick(s, raw);\n\
             }\n\
         }\n",
    );
    let util = resolve_class(db.db(), "p", "Util");
    let list_tid = resolve_class(db.db(), "java.util", "List");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let str_ty = raw_ty(db.db(), str_tid);
    let list_str = applied_ty(
        db.db(),
        list_tid,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let wrap_idx = member_index_named(db.db(), util, "wrap");
    let pick_idx = member_index_named(db.db(), util, "pick");
    let wrap_name = ResolvedName::Member {
        owner: util,
        member_index: wrap_idx,
    };
    let pick_name = ResolvedName::Member {
        owner: util,
        member_index: pick_idx,
    };

    let mut ctx = ctx_for_member_named(db.db(), sf, 0, util, "use");
    let wrap_call = find_call_named(&ctx, "wrap");
    let pick_call = find_call_named(&ctx, "pick");
    let wrap_arg1 = match &ctx.bwsm.body.exprs[wrap_call] {
        Expr::Call { args, .. } => args[1],
        _ => panic!("expected Call"),
    };

    // Unchecked via `unchecked_args`: `List<String>` erases to raw `List`.
    ctx.in_progress.invocations.insert(
        wrap_call,
        make_invocation(util, wrap_idx, vec![(wrap_arg1, list_str)], false),
    );
    let erased_list = erased_invocation_type(
        &ctx,
        wrap_call,
        &wrap_name,
        Some(raw_ty(db.db(), util)),
        &InferTy::Resolved(list_str),
    )
    .expect("unchecked invocation erases inferred List<String>");
    assert!(matches!(
        erased_list.kind(db.db()),
        TypeKind::Applied { base, args, .. } if *base == list_tid && args.is_empty()
    ));

    // Unchecked via `unchecked_bound = true`: `String` erases to `String`.
    ctx.in_progress
        .invocations
        .insert(pick_call, make_invocation(util, pick_idx, Vec::new(), true));
    let erased_str = erased_invocation_type(
        &ctx,
        pick_call,
        &pick_name,
        Some(raw_ty(db.db(), util)),
        &InferTy::Resolved(str_ty),
    )
    .expect("unchecked bound erases inferred String");
    assert_eq!(erased_str, str_ty);

    // Unresolved `InferTy::Var` or `Error` returns `None`.
    let fresh = ctx.table.fresh_var();
    assert!(
        erased_invocation_type(
            &ctx,
            pick_call,
            &pick_name,
            Some(raw_ty(db.db(), util)),
            &fresh,
        )
        .is_none()
    );
    assert!(
        erased_invocation_type(
            &ctx,
            pick_call,
            &pick_name,
            Some(raw_ty(db.db(), util)),
            &InferTy::Resolved(Type::new_error(db.db())),
        )
        .is_none()
    );

    // Member mismatch in `invocations` map does not treat call as unchecked.
    assert!(
        erased_invocation_type(
            &ctx,
            pick_call,
            &wrap_name,
            Some(raw_ty(db.db(), util)),
            &InferTy::Resolved(str_ty),
        )
        .is_none()
    );
}
