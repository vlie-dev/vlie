// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for [`CandidateOps::extension_function`], [`CandidateOps::member_extension_function`],
//! [`CandidateOps::extension_property`], and [`CandidateOps::operator_function`].

use vlie_declaration_index::source_facade;
use vlie_hir_queries::local_class_type_id;
use vlie_inference_context::state::{Candidate, Receiver, Site};
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{SourceFile, TestDb, TypeId};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

use crate::common::{
    add_kotlin_stdlib_stubs, applied_ty, context_for, member_index_named, resolve_class,
};

fn setup_kotlin(src: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(src);
    db.seal_workspace();
    (db, sf)
}

fn bare<'db>(db: &'db dyn vlie_salsa::Db, tid: TypeId<'db>) -> Type<'db> {
    applied_ty(db, tid, &[], Nullability::NotNull)
}

fn member<'db>(owner: TypeId<'db>, member_index: u32) -> ResolvedName<'db> {
    ResolvedName::Member {
        owner,
        member_index,
    }
}

#[test]
fn extension_function_top_level_prepends_receiver_and_populates_extended() {
    let (db, sf) = setup_kotlin(
        "package p\n\
         fun String.repeatScaled(times: Int): String = this\n\
         fun plain(x: Int): Int = x\n\
         fun driver() {}\n",
    );
    let str_tid = resolve_class(db.db(), "kotlin", "String");
    let int_tid = resolve_class(db.db(), "kotlin", "Int");
    let ctx = context_for(db.db(), sf, 2, 0);
    let ext_name = ResolvedName::TopLevelFn {
        file: sf.file_id(db.db()),
        item_index: 0,
    };
    let plain_name = ResolvedName::TopLevelFn {
        file: sf.file_id(db.db()),
        item_index: 1,
    };
    let cand = Candidate::extension_function(&ctx, &ext_name, Site::Declared).expect("ext");
    assert_eq!(cand.method_name.as_str(), "repeatScaled");
    assert_eq!(cand.params.len(), 2);
    assert!(
        matches!(cand.params[0].kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid)
    );
    assert!(
        matches!(cand.params[1].kind(db.db()), TypeKind::Applied { base, .. } if *base == int_tid)
    );
    assert!(
        matches!(cand.result.probe().kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid)
    );
    let extended = cand.extended.expect("extended");
    assert!(matches!(extended.kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid));
    assert!(cand.dispatch.is_none());
    assert!(Candidate::extension_function(&ctx, &plain_name, Site::Declared).is_none());
}

#[test]
fn extension_function_top_level_generic_tracks_own_type_params_and_bounds() {
    let (db, sf) = setup_kotlin(
        "package p\n\
         class Box<T>\n\
         fun <T : Any> T.boxWith(other: T): Box<T> = Box()\n\
         fun driver() {}\n",
    );
    let box_tid = resolve_class(db.db(), "p", "Box");
    let any_tid = resolve_class(db.db(), "kotlin", "Any");
    let ctx = context_for(db.db(), sf, 2, 0);
    let ext_name = ResolvedName::TopLevelFn {
        file: sf.file_id(db.db()),
        item_index: 1,
    };
    let cand = Candidate::extension_function(&ctx, &ext_name, Site::Declared).expect("boxWith");
    let own = cand.type_params.as_ref().expect("own T");
    assert_eq!(own.names.as_ref(), &["T"]);
    assert_eq!(own.bounds.len(), 1);
    assert!(
        matches!(own.bounds[0][0].kind(db.db()), TypeKind::Applied { base, .. } if *base == any_tid)
    );
    assert_eq!(cand.params.len(), 2);
    assert!(
        matches!(cand.params[0].kind(db.db()), TypeKind::TypeParam { owner, index: 0 } if *owner == own.owner)
    );
    assert!(
        matches!(cand.params[1].kind(db.db()), TypeKind::TypeParam { owner, index: 0 } if *owner == own.owner)
    );
    match cand.result.probe().kind(db.db()) {
        TypeKind::Applied { base, args, .. } => {
            assert_eq!(*base, box_tid);
            assert!(
                matches!(args[0], TypeArg::Invariant(a) if matches!(a.kind(db.db()), TypeKind::TypeParam { owner, index: 0 } if *owner == own.owner))
            );
        }
        other => panic!("expected Box<T>, got {other:?}"),
    }
}

#[test]
fn extension_function_top_level_via_file_facade_member_and_rejects_non_ext() {
    let (db, sf) = setup_kotlin(
        "package p\n\
         fun String.tag(code: Int): Boolean = true\n\
         fun normal(x: Int): Int = x\n\
         val topVal: Int = 1\n\
         fun driver() {}\n",
    );
    let str_tid = resolve_class(db.db(), "kotlin", "String");
    let int_tid = resolve_class(db.db(), "kotlin", "Int");
    let bool_tid = resolve_class(db.db(), "kotlin", "Boolean");
    let facade = source_facade(db.db(), sf).expect("facade");
    let ctx = context_for(db.db(), sf, 3, 0);
    let cand = Candidate::extension_function(&ctx, &member(facade, 0), Site::Declared)
        .expect("facade ext");
    assert_eq!(cand.method_name.as_str(), "tag");
    assert_eq!(cand.params.len(), 2);
    assert!(
        matches!(cand.params[0].kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid)
    );
    assert!(
        matches!(cand.params[1].kind(db.db()), TypeKind::Applied { base, .. } if *base == int_tid)
    );
    assert!(
        matches!(cand.result.probe().kind(db.db()), TypeKind::Applied { base, .. } if *base == bool_tid)
    );
    assert!(Candidate::extension_function(&ctx, &member(facade, 1), Site::Declared).is_none());
    assert!(Candidate::extension_function(&ctx, &member(facade, 2), Site::Declared).is_none());
    assert!(Candidate::extension_function(&ctx, &ResolvedName::Error, Site::Declared).is_none());
    assert!(
        Candidate::extension_function(&ctx, &ResolvedName::Type(facade), Site::Declared).is_none()
    );
}

#[test]
fn extension_function_member_on_generic_class_reads_declared_and_receiver_sites() {
    let (db, sf) = setup_kotlin(
        "package p\n\
         class Scope<E> {\n\
             fun String.attach(item: E): E = item\n\
             fun plain(item: E): E = item\n\
         }\n\
         fun driver() {}\n",
    );
    let scope_tid = resolve_class(db.db(), "p", "Scope");
    let str_tid = resolve_class(db.db(), "kotlin", "String");
    let int_tid = resolve_class(db.db(), "kotlin", "Int");
    let att_idx = member_index_named(db.db(), scope_tid, "attach");
    let plain_idx = member_index_named(db.db(), scope_tid, "plain");
    let ctx = context_for(db.db(), sf, 1, 0);
    let int_ty = bare(db.db(), int_tid);
    let scope_int = applied_ty(
        db.db(),
        scope_tid,
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );
    let at_decl = Candidate::extension_function(&ctx, &member(scope_tid, att_idx), Site::Declared)
        .expect("decl");
    assert_eq!(at_decl.params.len(), 2);
    assert!(
        matches!(at_decl.params[0].kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid)
    );
    assert!(
        matches!(at_decl.params[1].kind(db.db()), TypeKind::TypeParam { owner, index: 0 } if *owner == scope_tid)
    );
    assert!(at_decl.dispatch.is_none());
    let at_recv = Candidate::extension_function(
        &ctx,
        &member(scope_tid, att_idx),
        Site::Receiver(Receiver::written(scope_int)),
    )
    .expect("recv");
    assert_eq!(at_recv.params.len(), 2);
    assert!(
        matches!(at_recv.params[0].kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid)
    );
    assert_eq!(at_recv.params[1], int_ty);
    assert_eq!(at_recv.result.probe(), int_ty);
    assert_eq!(at_recv.dispatch, Some(scope_int));
    let ext_variant = ResolvedName::Extension {
        receiver: scope_tid,
        member_index: att_idx,
    };
    let via_ext = Candidate::extension_function(
        &ctx,
        &ext_variant,
        Site::Receiver(Receiver::written(scope_int)),
    )
    .expect("ext variant");
    assert_eq!(via_ext.params[1], int_ty);
    assert_eq!(via_ext.dispatch, Some(scope_int));
    assert!(
        Candidate::extension_function(&ctx, &member(scope_tid, plain_idx), Site::Declared)
            .is_none()
    );
}

#[test]
fn member_extension_function_substitutes_generic_owner_and_subclass_dispatch() {
    let (db, sf) = setup_kotlin(
        "package p\n\
         open class Scope<E> {\n\
             fun E.merge(other: E): E = other\n\
             fun regular(x: E): E = x\n\
         }\n\
         class StrScope : Scope<String>()\n\
         class Unrelated\n\
         fun driver() {}\n",
    );
    let scope_tid = resolve_class(db.db(), "p", "Scope");
    let str_scope_tid = resolve_class(db.db(), "p", "StrScope");
    let unrel_tid = resolve_class(db.db(), "p", "Unrelated");
    let str_tid = resolve_class(db.db(), "kotlin", "String");
    let int_tid = resolve_class(db.db(), "kotlin", "Int");
    let merge_idx = member_index_named(db.db(), scope_tid, "merge");
    let reg_idx = member_index_named(db.db(), scope_tid, "regular");
    let ctx = context_for(db.db(), sf, 3, 0);
    let int_ty = bare(db.db(), int_tid);
    let str_ty = bare(db.db(), str_tid);
    let scope_int = applied_ty(
        db.db(),
        scope_tid,
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );
    let c_direct =
        Candidate::member_extension_function(&ctx, &member(scope_tid, merge_idx), scope_int)
            .expect("direct");
    assert_eq!(c_direct.params, vec![int_ty, int_ty]);
    assert_eq!(c_direct.result.probe(), int_ty);
    assert_eq!(c_direct.dispatch, Some(scope_int));
    assert_eq!(c_direct.extended, Some(int_ty));
    let sub_ty = bare(db.db(), str_scope_tid);
    let c_sub = Candidate::member_extension_function(&ctx, &member(scope_tid, merge_idx), sub_ty)
        .expect("sub");
    assert_eq!(c_sub.params, vec![str_ty, str_ty]);
    assert_eq!(c_sub.result.probe(), str_ty);
    assert_eq!(c_sub.dispatch, Some(sub_ty));
    assert_eq!(c_sub.extended, Some(str_ty));
    let unrel_ty = bare(db.db(), unrel_tid);
    let c_unrel =
        Candidate::member_extension_function(&ctx, &member(scope_tid, merge_idx), unrel_ty)
            .expect("unrel");
    assert!(c_unrel.cls_subst.is_none());
    assert!(c_unrel.dispatch.is_none());
    assert!(
        matches!(c_unrel.params[0].kind(db.db()), TypeKind::TypeParam { owner, index: 0 } if *owner == scope_tid)
    );
    assert!(
        Candidate::member_extension_function(&ctx, &member(scope_tid, reg_idx), scope_int)
            .is_none()
    );
    let ext_var = ResolvedName::Extension {
        receiver: scope_tid,
        member_index: merge_idx,
    };
    assert!(Candidate::member_extension_function(&ctx, &ext_var, scope_int).is_none());
    let top_fn = ResolvedName::TopLevelFn {
        file: sf.file_id(db.db()),
        item_index: 3,
    };
    assert!(Candidate::member_extension_function(&ctx, &top_fn, scope_int).is_none());
}

#[test]
fn member_extension_function_combines_owner_and_own_method_type_params() {
    let (db, sf) = setup_kotlin(
        "package p\n\
         class Pair<A, B>\n\
         class Env<K> { fun <V> K.pairWith(value: V): Pair<K, V> = Pair() }\n\
         fun driver() {}\n",
    );
    let pair_tid = resolve_class(db.db(), "p", "Pair");
    let env_tid = resolve_class(db.db(), "p", "Env");
    let str_tid = resolve_class(db.db(), "kotlin", "String");
    let pw_idx = member_index_named(db.db(), env_tid, "pairWith");
    let ctx = context_for(db.db(), sf, 2, 0);
    let str_ty = bare(db.db(), str_tid);
    let env_str = applied_ty(
        db.db(),
        env_tid,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let cand = Candidate::member_extension_function(&ctx, &member(env_tid, pw_idx), env_str)
        .expect("pairWith");
    let own = cand.type_params.as_ref().expect("own V");
    assert_eq!(own.names.as_ref(), &["V"]);
    assert_eq!(cand.params.len(), 2);
    assert_eq!(cand.params[0], str_ty);
    assert!(
        matches!(cand.params[1].kind(db.db()), TypeKind::TypeParam { owner, index: 0 } if *owner == own.owner)
    );
    match cand.result.probe().kind(db.db()) {
        TypeKind::Applied { base, args, .. } => {
            assert_eq!(*base, pair_tid);
            assert!(matches!(args[0], TypeArg::Invariant(a) if a == str_ty));
            assert!(
                matches!(args[1], TypeArg::Invariant(b) if matches!(b.kind(db.db()), TypeKind::TypeParam { owner, index: 0 } if *owner == own.owner))
            );
        }
        other => panic!("expected Pair<String, V>, got {other:?}"),
    }
}

#[test]
fn extension_property_top_level_explicit_generic_and_inferred_on_facade() {
    let (db, sf) = setup_kotlin(
        "package p\n\
         class Box<T>\n\
         val String.firstChar: Char get() = 'a'\n\
         val <T> Box<T>.contents: T get() = error()\n\
         val String.score get() = 42\n\
         val regularTop: Int = 1\n\
         fun error(): Nothing = error()\n\
         fun driver() {}\n",
    );
    let box_tid = resolve_class(db.db(), "p", "Box");
    let str_tid = resolve_class(db.db(), "kotlin", "String");
    let char_tid = resolve_class(db.db(), "kotlin", "Char");
    let facade = source_facade(db.db(), sf).expect("facade");
    let ctx = context_for(db.db(), sf, 6, 0);
    let c_char = Candidate::extension_property(&ctx, &member(facade, 1), None).expect("firstChar");
    assert_eq!(c_char.method_name.as_str(), "firstChar");
    assert!(c_char.type_params.is_none());
    assert_eq!(c_char.params.len(), 1);
    assert!(
        matches!(c_char.params[0].kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid)
    );
    assert!(
        matches!(c_char.result.probe().kind(db.db()), TypeKind::Applied { base, .. } if *base == char_tid)
    );
    assert!(c_char.result.implicit_return.is_none());
    let c_gen = Candidate::extension_property(&ctx, &member(facade, 2), None).expect("contents");
    let own = c_gen.type_params.as_ref().expect("own T");
    assert_eq!(own.names.as_ref(), &["T"]);
    assert_eq!(c_gen.params.len(), 1);
    match c_gen.params[0].kind(db.db()) {
        TypeKind::Applied { base, args, .. } => {
            assert_eq!(*base, box_tid);
            assert!(
                matches!(args[0], TypeArg::Invariant(a) if matches!(a.kind(db.db()), TypeKind::TypeParam { owner, index: 0 } if *owner == own.owner))
            );
        }
        other => panic!("expected Box<T>, got {other:?}"),
    }
    assert!(
        matches!(c_gen.result.probe().kind(db.db()), TypeKind::TypeParam { owner, index: 0 } if *owner == own.owner)
    );
    let c_inf = Candidate::extension_property(&ctx, &member(facade, 3), None).expect("score");
    assert_eq!(c_inf.method_name.as_str(), "score");
    assert!(c_inf.result.implicit_return.is_some());
    assert!(Candidate::extension_property(&ctx, &member(facade, 4), None).is_none());
    assert!(Candidate::extension_property(&ctx, &member(facade, 5), None).is_none());
    let top_fn = ResolvedName::TopLevelFn {
        file: sf.file_id(db.db()),
        item_index: 5,
    };
    assert!(Candidate::extension_property(&ctx, &top_fn, None).is_none());
}

#[test]
fn extension_property_class_member_explicit_inferred_and_dispatched() {
    let (db, sf) = setup_kotlin(
        "package p\n\
         open class Ctx<V> {\n\
             val String.value: V get() = error()\n\
             val String.flag get() = true\n\
             val plain: Int = 0\n\
         }\n\
         class SubCtx : Ctx<String>()\n\
         fun error(): Nothing = error()\n\
         fun driver() {}\n",
    );
    let ctx_tid = resolve_class(db.db(), "p", "Ctx");
    let sub_tid = resolve_class(db.db(), "p", "SubCtx");
    let str_tid = resolve_class(db.db(), "kotlin", "String");
    let int_tid = resolve_class(db.db(), "kotlin", "Int");
    let val_idx = member_index_named(db.db(), ctx_tid, "value");
    let flag_idx = member_index_named(db.db(), ctx_tid, "flag");
    let plain_idx = member_index_named(db.db(), ctx_tid, "plain");
    let ctx = context_for(db.db(), sf, 3, 0);
    let int_ty = bare(db.db(), int_tid);
    let str_ty = bare(db.db(), str_tid);
    let ctx_int = applied_ty(
        db.db(),
        ctx_tid,
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );
    let c_none =
        Candidate::extension_property(&ctx, &member(ctx_tid, val_idx), None).expect("no dispatch");
    assert!(
        matches!(c_none.params[0].kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid)
    );
    assert!(
        matches!(c_none.result.probe().kind(db.db()), TypeKind::TypeParam { owner, index: 0 } if *owner == ctx_tid)
    );
    let c_disp = Candidate::extension_property(&ctx, &member(ctx_tid, val_idx), Some(ctx_int))
        .expect("dispatched");
    assert_eq!(c_disp.params, vec![str_ty]);
    assert_eq!(c_disp.result.probe(), int_ty);
    assert!(c_disp.cls_subst.is_some());
    let c_sub = Candidate::extension_property(
        &ctx,
        &member(ctx_tid, val_idx),
        Some(bare(db.db(), sub_tid)),
    )
    .expect("sub");
    assert_eq!(c_sub.result.probe(), str_ty);
    let ext_var = ResolvedName::Extension {
        receiver: ctx_tid,
        member_index: val_idx,
    };
    let c_ext = Candidate::extension_property(&ctx, &ext_var, Some(ctx_int)).expect("ext variant");
    assert_eq!(c_ext.result.probe(), int_ty);
    let c_flag =
        Candidate::extension_property(&ctx, &member(ctx_tid, flag_idx), None).expect("flag");
    assert!(c_flag.result.implicit_return.is_some());
    assert!(Candidate::extension_property(&ctx, &member(ctx_tid, plain_idx), None).is_none());
}

#[test]
fn extension_property_local_class_handles_explicit_and_inferred_types() {
    let (db, sf) = setup_kotlin(
        "package p\n\
         fun host() {\n\
             class LocalScope {\n\
                 val String.explicitLen: Int get() = 1\n\
                 val String.inferredFlag get() = true\n\
                 val nonExt: Int = 0\n\
             }\n\
         }\n",
    );
    let str_tid = resolve_class(db.db(), "kotlin", "String");
    let int_tid = resolve_class(db.db(), "kotlin", "Int");
    let ctx = context_for(db.db(), sf, 0, 0);
    let local_tid = local_class_type_id(db.db(), &ctx.bwsm.body, ctx.func, 0).expect("LocalScope");
    let c_exp =
        Candidate::extension_property(&ctx, &member(local_tid, 0), None).expect("explicitLen");
    assert_eq!(c_exp.method_name.as_str(), "explicitLen");
    assert_eq!(c_exp.params.len(), 1);
    assert!(
        matches!(c_exp.params[0].kind(db.db()), TypeKind::Applied { base, .. } if *base == str_tid)
    );
    assert!(
        matches!(c_exp.result.probe().kind(db.db()), TypeKind::Applied { base, .. } if *base == int_tid)
    );
    assert!(c_exp.result.implicit_return.is_none());
    let c_inf =
        Candidate::extension_property(&ctx, &member(local_tid, 1), None).expect("inferredFlag");
    assert_eq!(c_inf.method_name.as_str(), "inferredFlag");
    assert_eq!(c_inf.params.len(), 1);
    assert!(c_inf.result.implicit_return.is_some());
    assert!(Candidate::extension_property(&ctx, &member(local_tid, 2), None).is_none());
}

#[test]
fn extension_property_rejects_non_member_resolved_names() {
    let (db, sf) = setup_kotlin("package p\nclass A\nfun driver() {}\n");
    let a_tid = resolve_class(db.db(), "p", "A");
    let ctx = context_for(db.db(), sf, 1, 0);
    assert!(Candidate::extension_property(&ctx, &ResolvedName::Error, None).is_none());
    assert!(Candidate::extension_property(&ctx, &ResolvedName::Type(a_tid), None).is_none());
    assert!(
        Candidate::extension_property(
            &ctx,
            &ResolvedName::TopLevelFn {
                file: sf.file_id(db.db()),
                item_index: 1
            },
            None,
        )
        .is_none()
    );
}

#[test]
fn operator_function_accepts_public_generic_facade_and_member_operators() {
    let (db, sf) = setup_kotlin(
        "package p\n\
         class Vec\n\
         class Box<T>\n\
         operator fun Vec.plus(other: Vec): Vec = this\n\
         operator fun <T> Box<T>.plus(item: T): Box<T> = this\n\
         class Ops {\n\
             operator fun Vec.minus(other: Vec): Vec = this\n\
         }\n\
         fun driver() {}\n",
    );
    let vec_tid = resolve_class(db.db(), "p", "Vec");
    let box_tid = resolve_class(db.db(), "p", "Box");
    let ops_tid = resolve_class(db.db(), "p", "Ops");
    let facade = source_facade(db.db(), sf).expect("facade");
    let minus_idx = member_index_named(db.db(), ops_tid, "minus");
    let ctx = context_for(db.db(), sf, 5, 0);
    let vec_ty = bare(db.db(), vec_tid);
    let top_plus = ResolvedName::TopLevelFn {
        file: sf.file_id(db.db()),
        item_index: 2,
    };
    let c_plus = Candidate::operator_function(&ctx, &top_plus).expect("Vec.plus");
    assert_eq!(c_plus.method_name.as_str(), "plus");
    assert_eq!(c_plus.params, vec![vec_ty, vec_ty]);
    assert_eq!(c_plus.result.probe(), vec_ty);
    assert_eq!(c_plus.extended, Some(vec_ty));
    let c_fac = Candidate::operator_function(&ctx, &member(facade, 2)).expect("facade plus");
    assert_eq!(c_fac.params, vec![vec_ty, vec_ty]);
    let top_gen = ResolvedName::TopLevelFn {
        file: sf.file_id(db.db()),
        item_index: 3,
    };
    let c_gen = Candidate::operator_function(&ctx, &top_gen).expect("Box.plus");
    let own = c_gen.type_params.as_ref().expect("own T");
    assert_eq!(own.names.as_ref(), &["T"]);
    assert_eq!(c_gen.params.len(), 2);
    assert!(
        matches!(c_gen.params[0].kind(db.db()), TypeKind::Applied { base, .. } if *base == box_tid)
    );
    assert!(
        matches!(c_gen.params[1].kind(db.db()), TypeKind::TypeParam { owner, index: 0 } if *owner == own.owner)
    );
    let c_mem = Candidate::operator_function(&ctx, &member(ops_tid, minus_idx)).expect("Ops.minus");
    assert_eq!(c_mem.method_name.as_str(), "minus");
    assert_eq!(c_mem.params, vec![vec_ty, vec_ty]);
    let ext_var = ResolvedName::Extension {
        receiver: ops_tid,
        member_index: minus_idx,
    };
    let c_ext = Candidate::operator_function(&ctx, &ext_var).expect("ext Ops.minus");
    assert_eq!(c_ext.params, vec![vec_ty, vec_ty]);
}

#[test]
fn operator_function_accepts_same_file_private_and_rejects_cross_file_private() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (other_sf, other_fid) = db.add_kotlin(
        "package p\n\
         class Vec\n\
         private operator fun Vec.div(n: Int): Vec = this\n\
         operator fun Vec.rem(n: Int): Vec = this\n",
    );
    let (caller_sf, caller_fid) = db.add_kotlin(
        "package p\n\
         private operator fun Vec.times(n: Int): Vec = this\n\
         fun driver() {}\n",
    );
    db.seal_workspace();
    let vec_tid = resolve_class(db.db(), "p", "Vec");
    let int_tid = resolve_class(db.db(), "kotlin", "Int");
    let ctx = context_for(db.db(), caller_sf, 1, 0);
    let same_priv = ResolvedName::TopLevelFn {
        file: caller_fid,
        item_index: 0,
    };
    let c_same = Candidate::operator_function(&ctx, &same_priv).expect("same-file private");
    assert_eq!(c_same.method_name.as_str(), "times");
    assert_eq!(
        c_same.params,
        vec![bare(db.db(), vec_tid), bare(db.db(), int_tid)]
    );
    let cross_priv = ResolvedName::TopLevelFn {
        file: other_fid,
        item_index: 1,
    };
    assert!(Candidate::operator_function(&ctx, &cross_priv).is_none());
    let other_facade = source_facade(db.db(), other_sf).expect("other facade");
    assert!(Candidate::operator_function(&ctx, &member(other_facade, 1)).is_none());
    let cross_pub = ResolvedName::TopLevelFn {
        file: other_fid,
        item_index: 2,
    };
    let c_pub = Candidate::operator_function(&ctx, &cross_pub).expect("cross-file public");
    assert_eq!(c_pub.method_name.as_str(), "rem");
}

#[test]
fn operator_function_rejects_non_operator_non_extension_default_params_and_non_functions() {
    let (db, sf) = setup_kotlin(
        "package p\n\
         class Vec\n\
         fun Vec.notOp(other: Vec): Vec = this\n\
         operator fun noReceiver(a: Vec, b: Vec): Vec = a\n\
         operator fun Vec.withDefault(other: Vec = Vec()): Vec = this\n\
         val propItem: Int = 1\n\
         class Holder {\n\
             fun Vec.memberNotOp(other: Vec): Vec = this\n\
             operator fun Vec.memberDefault(n: Int = 1): Vec = this\n\
             operator fun memberNoRecv(n: Int): Int = n\n\
             val memberProp: Int = 2\n\
         }\n\
         fun driver() {}\n",
    );
    let holder_tid = resolve_class(db.db(), "p", "Holder");
    let fid = sf.file_id(db.db());
    let ctx = context_for(db.db(), sf, 6, 0);
    assert!(
        Candidate::operator_function(
            &ctx,
            &ResolvedName::TopLevelFn {
                file: fid,
                item_index: 1
            }
        )
        .is_none()
    );
    assert!(
        Candidate::operator_function(
            &ctx,
            &ResolvedName::TopLevelFn {
                file: fid,
                item_index: 2
            }
        )
        .is_none()
    );
    assert!(
        Candidate::operator_function(
            &ctx,
            &ResolvedName::TopLevelFn {
                file: fid,
                item_index: 3
            }
        )
        .is_none()
    );
    assert!(
        Candidate::operator_function(
            &ctx,
            &ResolvedName::TopLevelFn {
                file: fid,
                item_index: 4
            }
        )
        .is_none()
    );
    assert!(
        Candidate::operator_function(
            &ctx,
            &member(
                holder_tid,
                member_index_named(db.db(), holder_tid, "memberNotOp")
            )
        )
        .is_none()
    );
    assert!(
        Candidate::operator_function(
            &ctx,
            &member(
                holder_tid,
                member_index_named(db.db(), holder_tid, "memberDefault")
            )
        )
        .is_none()
    );
    assert!(
        Candidate::operator_function(
            &ctx,
            &member(
                holder_tid,
                member_index_named(db.db(), holder_tid, "memberNoRecv")
            )
        )
        .is_none()
    );
    assert!(
        Candidate::operator_function(
            &ctx,
            &member(
                holder_tid,
                member_index_named(db.db(), holder_tid, "memberProp")
            )
        )
        .is_none()
    );
    assert!(Candidate::operator_function(&ctx, &ResolvedName::Error).is_none());
    assert!(Candidate::operator_function(&ctx, &ResolvedName::Type(holder_tid)).is_none());
}

#[test]
fn operator_function_accepts_private_member_operator_in_same_file_and_rejects_cross_file() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    db.add_kotlin(
        "package p\n\
         class Vec\n\
         class RemoteOps { private operator fun Vec.plus(o: Vec): Vec = this }\n",
    );
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class LocalOps { private operator fun Vec.minus(o: Vec): Vec = this }\n\
         fun driver() {}\n",
    );
    db.seal_workspace();
    let remote_tid = resolve_class(db.db(), "p", "RemoteOps");
    let local_tid = resolve_class(db.db(), "p", "LocalOps");
    let plus_idx = member_index_named(db.db(), remote_tid, "plus");
    let minus_idx = member_index_named(db.db(), local_tid, "minus");
    let ctx = context_for(db.db(), sf, 1, 0);
    assert!(Candidate::operator_function(&ctx, &member(remote_tid, plus_idx)).is_none());
    let c_local = Candidate::operator_function(&ctx, &member(local_tid, minus_idx))
        .expect("local private member op");
    assert_eq!(c_local.method_name.as_str(), "minus");
    assert_eq!(c_local.params.len(), 2);
}

#[test]
fn operator_function_accepts_unary_and_indexed_get_set_operators() {
    let (db, sf) = setup_kotlin(
        "package p\n\
         class Vec\n\
         operator fun Vec.unaryMinus(): Vec = this\n\
         operator fun Vec.get(index: Int): Int = index\n\
         operator fun Vec.set(index: Int, value: Int) {}\n\
         fun driver() {}\n",
    );
    let vec_tid = resolve_class(db.db(), "p", "Vec");
    let int_tid = resolve_class(db.db(), "kotlin", "Int");
    let unit_tid = resolve_class(db.db(), "kotlin", "Unit");
    let fid = sf.file_id(db.db());
    let ctx = context_for(db.db(), sf, 4, 0);
    let vec_ty = bare(db.db(), vec_tid);
    let int_ty = bare(db.db(), int_tid);
    let c_un = Candidate::operator_function(
        &ctx,
        &ResolvedName::TopLevelFn {
            file: fid,
            item_index: 1,
        },
    )
    .expect("unaryMinus");
    assert_eq!(c_un.params, vec![vec_ty]);
    assert_eq!(c_un.result.probe(), vec_ty);
    let c_get = Candidate::operator_function(
        &ctx,
        &ResolvedName::TopLevelFn {
            file: fid,
            item_index: 2,
        },
    )
    .expect("get");
    assert_eq!(c_get.params, vec![vec_ty, int_ty]);
    assert_eq!(c_get.result.probe(), int_ty);
    let c_set = Candidate::operator_function(
        &ctx,
        &ResolvedName::TopLevelFn {
            file: fid,
            item_index: 3,
        },
    )
    .expect("set");
    assert_eq!(c_set.params, vec![vec_ty, int_ty, int_ty]);
    assert!(
        matches!(c_set.result.probe().kind(db.db()), TypeKind::Applied { base, .. } if *base == unit_tid)
    );
}

#[test]
fn extension_function_preserves_nullable_extension_receiver_type() {
    let (db, sf) = setup_kotlin(
        "package p\n\
         fun String?.orEmptyLen(): Int = 0\n\
         fun driver() {}\n",
    );
    let str_tid = resolve_class(db.db(), "kotlin", "String");
    let int_tid = resolve_class(db.db(), "kotlin", "Int");
    let ctx = context_for(db.db(), sf, 1, 0);
    let name = ResolvedName::TopLevelFn {
        file: sf.file_id(db.db()),
        item_index: 0,
    };
    let cand = Candidate::extension_function(&ctx, &name, Site::Declared).expect("orEmptyLen");
    assert_eq!(cand.params.len(), 1);
    assert_eq!(
        cand.params[0],
        applied_ty(db.db(), str_tid, &[], Nullability::Nullable)
    );
    assert_eq!(
        cand.extended,
        Some(applied_ty(db.db(), str_tid, &[], Nullability::Nullable))
    );
    assert_eq!(cand.result.probe(), bare(db.db(), int_tid));
}

#[test]
fn extension_property_preserves_nullable_extension_receiver_and_return_types() {
    let (db, sf) = setup_kotlin(
        "package p\n\
         val String?.safeTag: String? get() = this\n\
         fun driver() {}\n",
    );
    let str_tid = resolve_class(db.db(), "kotlin", "String");
    let facade = source_facade(db.db(), sf).expect("facade");
    let ctx = context_for(db.db(), sf, 1, 0);
    let str_null = applied_ty(db.db(), str_tid, &[], Nullability::Nullable);
    let cand = Candidate::extension_property(&ctx, &member(facade, 0), None).expect("safeTag");
    assert_eq!(cand.params, vec![str_null]);
    assert_eq!(cand.result.probe(), str_null);
}

#[test]
fn extension_property_on_generic_member_class_with_own_type_param_and_dispatch() {
    let (db, sf) = setup_kotlin(
        "package p\n\
         class Pair<A, B>\n\
         class Holder<E> {\n\
             val <T> T.paired: Pair<E, T> get() = Pair()\n\
         }\n\
         fun driver() {}\n",
    );
    let pair_tid = resolve_class(db.db(), "p", "Pair");
    let holder_tid = resolve_class(db.db(), "p", "Holder");
    let str_tid = resolve_class(db.db(), "kotlin", "String");
    let paired_idx = member_index_named(db.db(), holder_tid, "paired");
    let ctx = context_for(db.db(), sf, 2, 0);
    let str_ty = bare(db.db(), str_tid);
    let holder_str = applied_ty(
        db.db(),
        holder_tid,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let cand =
        Candidate::extension_property(&ctx, &member(holder_tid, paired_idx), Some(holder_str))
            .expect("paired");
    let own = cand.type_params.as_ref().expect("own T");
    assert_eq!(own.names.as_ref(), &["T"]);
    assert!(
        matches!(cand.params[0].kind(db.db()), TypeKind::TypeParam { owner, index: 0 } if *owner == own.owner)
    );
    match cand.result.probe().kind(db.db()) {
        TypeKind::Applied { base, args, .. } => {
            assert_eq!(*base, pair_tid);
            assert!(matches!(args[0], TypeArg::Invariant(a) if a == str_ty));
            assert!(
                matches!(args[1], TypeArg::Invariant(b) if matches!(b.kind(db.db()), TypeKind::TypeParam { owner, index: 0 } if *owner == own.owner))
            );
        }
        other => panic!("expected Pair<String, T>, got {other:?}"),
    }
}

#[test]
fn extension_function_top_level_expression_body_tracks_implicit_return() {
    let (db, sf) = setup_kotlin(
        "package p\n\
         fun String.twice() = this\n\
         fun driver() {}\n",
    );
    let str_tid = resolve_class(db.db(), "kotlin", "String");
    let ctx = context_for(db.db(), sf, 1, 0);
    let name = ResolvedName::TopLevelFn {
        file: sf.file_id(db.db()),
        item_index: 0,
    };
    let cand = Candidate::extension_function(&ctx, &name, Site::Declared).expect("twice");
    assert_eq!(cand.params, vec![bare(db.db(), str_tid)]);
    assert!(cand.result.implicit_return.is_some());
}

#[test]
fn extension_property_local_class_generic_extension_property() {
    let (db, sf) = setup_kotlin(
        "package p\n\
         class Box<X>\n\
         fun host() {\n\
             class LocalOps {\n\
                 val <T> Box<T>.unwrapped: T get() = error()\n\
             }\n\
         }\n\
         fun error(): Nothing = error()\n",
    );
    let box_tid = resolve_class(db.db(), "p", "Box");
    let ctx = context_for(db.db(), sf, 1, 0);
    let local_tid = local_class_type_id(db.db(), &ctx.bwsm.body, ctx.func, 0).expect("LocalOps");
    let cand = Candidate::extension_property(&ctx, &member(local_tid, 0), None).expect("unwrapped");
    let own = cand.type_params.as_ref().expect("own T");
    assert_eq!(own.names.as_ref(), &["T"]);
    assert!(matches!(
        cand.params[0].kind(db.db()),
        TypeKind::Applied { base, args, .. }
            if *base == box_tid && matches!(args[0], TypeArg::Invariant(a) if matches!(a.kind(db.db()), TypeKind::TypeParam { owner, index: 0 } if *owner == own.owner))
    ));
    assert!(
        matches!(cand.result.probe().kind(db.db()), TypeKind::TypeParam { owner, index: 0 } if *owner == own.owner)
    );
}

#[test]
fn operator_function_accepts_nullable_receiver_and_generic_bounds() {
    let (db, sf) = setup_kotlin(
        "package p\n\
         interface NumLike\n\
         operator fun <T : NumLike> T?.plus(other: T): T = other\n\
         fun driver() {}\n",
    );
    let nl_tid = resolve_class(db.db(), "p", "NumLike");
    let ctx = context_for(db.db(), sf, 2, 0);
    let name = ResolvedName::TopLevelFn {
        file: sf.file_id(db.db()),
        item_index: 1,
    };
    let cand = Candidate::operator_function(&ctx, &name).expect("plus");
    let own = cand.type_params.as_ref().expect("own T");
    assert_eq!(own.names.as_ref(), &["T"]);
    assert!(
        matches!(own.bounds[0][0].kind(db.db()), TypeKind::Applied { base, .. } if *base == nl_tid)
    );
    assert_eq!(cand.params.len(), 2);
    assert_eq!(cand.params[0].nullability(db.db()), Nullability::Nullable);
    assert_eq!(cand.params[1].nullability(db.db()), Nullability::NotNull);
}

#[test]
fn member_extension_function_on_multi_level_generic_inheritance_chain() {
    let (db, sf) = setup_kotlin(
        "package p\n\
         open class Root<A> { fun String.emit(a: A): A = a }\n\
         open class Mid<B> : Root<B>()\n\
         class Leaf : Mid<Int>()\n\
         fun driver() {}\n",
    );
    let root_tid = resolve_class(db.db(), "p", "Root");
    let leaf_tid = resolve_class(db.db(), "p", "Leaf");
    let str_tid = resolve_class(db.db(), "kotlin", "String");
    let int_tid = resolve_class(db.db(), "kotlin", "Int");
    let emit_idx = member_index_named(db.db(), root_tid, "emit");
    let ctx = context_for(db.db(), sf, 3, 0);
    let leaf_ty = bare(db.db(), leaf_tid);
    let cand = Candidate::member_extension_function(&ctx, &member(root_tid, emit_idx), leaf_ty)
        .expect("emit");
    assert_eq!(
        cand.params,
        vec![bare(db.db(), str_tid), bare(db.db(), int_tid)]
    );
    assert_eq!(cand.result.probe(), bare(db.db(), int_tid));
    assert_eq!(cand.dispatch, Some(leaf_ty));
}

#[test]
fn extension_function_top_level_vararg_parameter_preserved() {
    let (db, sf) = setup_kotlin(
        "package p\n\
         fun String.joinAll(vararg parts: String): String = this\n\
         fun driver() {}\n",
    );
    let str_tid = resolve_class(db.db(), "kotlin", "String");
    let ctx = context_for(db.db(), sf, 1, 0);
    let name = ResolvedName::TopLevelFn {
        file: sf.file_id(db.db()),
        item_index: 0,
    };
    let cand = Candidate::extension_function(&ctx, &name, Site::Declared).expect("joinAll");
    assert!(cand.varargs);
    assert_eq!(cand.params.len(), 2);
    assert_eq!(cand.params[0], bare(db.db(), str_tid));
    assert_eq!(cand.params[1], bare(db.db(), str_tid));
}

#[test]
fn operator_function_with_nested_class_member_extension_resolves_fqn() {
    let (db, sf) = setup_kotlin(
        "package p\n\
         class Vec\n\
         class Outer {\n\
             class Inner {\n\
                 operator fun Vec.plus(other: Vec): Vec = this\n\
             }\n\
         }\n\
         fun driver() {}\n",
    );
    let vec_tid = resolve_class(db.db(), "p", "Vec");
    let outer_tid = resolve_class(db.db(), "p", "Outer");
    let inner_tid = vlie_declaration_index::declared_nested_type_id(db.db(), outer_tid, "Inner")
        .expect("Inner");
    let plus_idx = member_index_named(db.db(), inner_tid, "plus");
    let ctx = context_for(db.db(), sf, 2, 0);
    let vec_ty = bare(db.db(), vec_tid);
    let cand = Candidate::operator_function(&ctx, &member(inner_tid, plus_idx)).expect("nested op");
    assert_eq!(cand.method_name.as_str(), "plus");
    assert_eq!(cand.params, vec![vec_ty, vec_ty]);
    assert_eq!(cand.result.probe(), vec_ty);
}

#[test]
fn extension_property_on_nested_class_with_dispatch_substitutes_class_args() {
    let (db, sf) = setup_kotlin(
        "package p\n\
         class Outer {\n\
             class Inner<V> {\n\
                 val String.item: V get() = error()\n\
             }\n\
         }\n\
         fun error(): Nothing = error()\n\
         fun driver() {}\n",
    );
    let outer_tid = resolve_class(db.db(), "p", "Outer");
    let inner_tid = vlie_declaration_index::declared_nested_type_id(db.db(), outer_tid, "Inner")
        .expect("Inner");
    let int_tid = resolve_class(db.db(), "kotlin", "Int");
    let item_idx = member_index_named(db.db(), inner_tid, "item");
    let ctx = context_for(db.db(), sf, 2, 0);
    let int_ty = bare(db.db(), int_tid);
    let inner_int = applied_ty(
        db.db(),
        inner_tid,
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );
    let cand = Candidate::extension_property(&ctx, &member(inner_tid, item_idx), Some(inner_int))
        .expect("nested prop");
    assert_eq!(cand.result.probe(), int_ty);
}

#[test]
fn extension_function_on_nested_class_and_operator_with_invoke_convention() {
    let (db, sf) = setup_kotlin(
        "package p\n\
         class Runner\n\
         class Outer {\n\
             class Box<E> { fun String.deliver(x: E): E = x }\n\
         }\n\
         operator fun Runner.invoke(n: Int): String = \"ok\"\n\
         fun driver() {}\n",
    );
    let run_tid = resolve_class(db.db(), "p", "Runner");
    let outer_tid = resolve_class(db.db(), "p", "Outer");
    let box_tid =
        vlie_declaration_index::declared_nested_type_id(db.db(), outer_tid, "Box").expect("Box");
    let str_tid = resolve_class(db.db(), "kotlin", "String");
    let int_tid = resolve_class(db.db(), "kotlin", "Int");
    let del_idx = member_index_named(db.db(), box_tid, "deliver");
    let ctx = context_for(db.db(), sf, 3, 0);
    let int_ty = bare(db.db(), int_tid);
    let box_int = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );
    let c_del = Candidate::member_extension_function(&ctx, &member(box_tid, del_idx), box_int)
        .expect("deliver");
    assert_eq!(c_del.params, vec![bare(db.db(), str_tid), int_ty]);
    assert_eq!(c_del.result.probe(), int_ty);
    assert_eq!(c_del.dispatch, Some(box_int));
    let inv_name = ResolvedName::TopLevelFn {
        file: sf.file_id(db.db()),
        item_index: 2,
    };
    let c_inv = Candidate::operator_function(&ctx, &inv_name).expect("invoke");
    assert_eq!(c_inv.method_name.as_str(), "invoke");
    assert_eq!(c_inv.params, vec![bare(db.db(), run_tid), int_ty]);
    assert_eq!(c_inv.result.probe(), bare(db.db(), str_tid));
}
