// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `property_of_receiver` and `maybe_emit_selected_receiver_coercion`.

use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::Expr;
use vlie_inference_candidate_preparation::candidate_preparation::{
    maybe_emit_selected_receiver_coercion, property_of_receiver,
};
use vlie_inference_context::state::Site;
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TestDb;
use vlie_type_model::{
    InferTy, Nullability, Type, TypeKind, WarningEnhancement, WarningEnhancementOrigin,
};

use super::{
    applied_ty, ctx_for_member_named, disable_platform_coercion, enable_platform_coercion,
    find_call_named, java_db, kotlin_db, raw_ty,
};
use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, context_for, find_all_exprs_sorted, find_expr,
    make_candidate, member_index_named, resolve_class,
};

#[test]
fn property_of_receiver_handles_instance_static_qualifier_and_java_guard() {
    let (db_k, sf_k) = kotlin_db(
        "package p\n\
         open class Parent<T>(val item: T)\n\
         class Child : Parent<String>(\"hi\") {\n\
             val own: Int = 1\n\
             companion object {\n\
                 val STATIC_TAG: String = \"tag\"\n\
             }\n\
         }\n\
         fun caller(c: Child) {\n\
             c.own\n\
             Child.STATIC_TAG\n\
         }\n",
    );
    let child = resolve_class(db_k.db(), "p", "Child");
    let str_tid = resolve_class(db_k.db(), "kotlin", "String");
    let int_tid = resolve_class(db_k.db(), "kotlin", "Int");
    let child_ty = raw_ty(db_k.db(), child);
    let mut ctx_k = context_for(db_k.db(), sf_k, 2, 0);

    let accesses = find_all_exprs_sorted(&ctx_k, |e| matches!(e, Expr::FieldAccess { .. }));
    assert_eq!(accesses.len(), 2);
    let Expr::FieldAccess {
        receiver: inst_recv,
        ..
    } = ctx_k.bwsm.body.exprs[accesses[0]]
    else {
        panic!("expected FieldAccess");
    };
    let Expr::FieldAccess {
        receiver: cls_recv, ..
    } = ctx_k.bwsm.body.exprs[accesses[1]]
    else {
        panic!("expected FieldAccess");
    };

    // Missing receiver or non-resolved ty -> None.
    assert!(
        property_of_receiver(&ctx_k, None, &Some(InferTy::Resolved(child_ty)), "own").is_none()
    );
    assert!(property_of_receiver(&ctx_k, Some(inst_recv), &None, "own").is_none());
    let fresh = ctx_k.table.fresh_var();
    assert!(property_of_receiver(&ctx_k, Some(inst_recv), &Some(fresh), "own").is_none());

    // Instance receiver finds own and inherited generic properties.
    let own_field = property_of_receiver(
        &ctx_k,
        Some(inst_recv),
        &Some(InferTy::Resolved(child_ty)),
        "own",
    )
    .expect("instance own property");
    assert_eq!(own_field.owner, child);
    assert!(matches!(
        own_field.ty.kind(db_k.db()),
        TypeKind::Applied { base, .. } if *base == int_tid
    ));

    let inherited_field = property_of_receiver(
        &ctx_k,
        Some(inst_recv),
        &Some(InferTy::Resolved(child_ty)),
        "item",
    )
    .expect("inherited generic property");
    assert!(matches!(
        inherited_field.ty.kind(db_k.db()),
        TypeKind::Applied { base, .. } if *base == str_tid
    ));
    assert!(
        property_of_receiver(
            &ctx_k,
            Some(inst_recv),
            &Some(InferTy::Resolved(child_ty)),
            "missing",
        )
        .is_none()
    );

    // Class qualifier (`record_type_name`) uses StaticOnly -> instance `own` is not found!
    ctx_k.in_progress.record_type_name(cls_recv, child);
    assert!(
        property_of_receiver(
            &ctx_k,
            Some(cls_recv),
            &Some(InferTy::Resolved(child_ty)),
            "own"
        )
        .is_none()
    );

    // Java context always returns None.
    let (db_j, sf_j) = java_db(
        "package p;\n\
         public class J {\n\
             public int x;\n\
             void use(J j) { int v = j.x; }\n\
         }\n",
    );
    let j_tid = resolve_class(db_j.db(), "p", "J");
    let ctx_j = ctx_for_member_named(db_j.db(), sf_j, 0, j_tid, "use");
    let fa_j = find_expr(&ctx_j, |e| matches!(e, Expr::FieldAccess { .. }));
    let Expr::FieldAccess {
        receiver: recv_j, ..
    } = ctx_j.bwsm.body.exprs[fa_j]
    else {
        panic!("expected FieldAccess");
    };
    assert!(
        property_of_receiver(
            &ctx_j,
            Some(recv_j),
            &Some(InferTy::Resolved(raw_ty(db_j.db(), j_tid))),
            "x",
        )
        .is_none()
    );
}

#[test]
fn property_of_receiver_finds_java_static_field_via_class_qualifier_in_kotlin() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    let (_sf_java, _) = db.add_java(
        "package j;\n\
         public class Constants {\n\
             public static String LABEL = \"ok\";\n\
             public int instanceOnly = 42;\n\
         }\n",
    );
    let (sf_kt, _) = db.add_kotlin(
        "package k\n\
         import j.Constants\n\
         fun caller(c: Constants) {\n\
             Constants.LABEL\n\
             c.instanceOnly\n\
         }\n",
    );
    db.seal_workspace();

    let constants = resolve_class(db.db(), "j", "Constants");
    let const_ty = raw_ty(db.db(), constants);
    let mut ctx = context_for(db.db(), sf_kt, 0, 0);
    let accesses = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::FieldAccess { .. }));
    assert_eq!(accesses.len(), 2);
    let Expr::FieldAccess {
        receiver: static_recv,
        ..
    } = ctx.bwsm.body.exprs[accesses[0]]
    else {
        panic!("expected FieldAccess");
    };
    let Expr::FieldAccess {
        receiver: inst_recv,
        ..
    } = ctx.bwsm.body.exprs[accesses[1]]
    else {
        panic!("expected FieldAccess");
    };

    // Mark `static_recv` as a static type name -> StaticOnly finds `LABEL`, skips `instanceOnly`.
    ctx.in_progress.record_type_name(static_recv, constants);
    let label = property_of_receiver(
        &ctx,
        Some(static_recv),
        &Some(InferTy::Resolved(const_ty)),
        "LABEL",
    )
    .expect("Java static field via class qualifier");
    assert_eq!(label.owner, constants);
    assert!(
        property_of_receiver(
            &ctx,
            Some(static_recv),
            &Some(InferTy::Resolved(const_ty)),
            "instanceOnly",
        )
        .is_none()
    );

    // Instance receiver finds `instanceOnly` under InstanceOnly scope.
    let inst = property_of_receiver(
        &ctx,
        Some(inst_recv),
        &Some(InferTy::Resolved(const_ty)),
        "instanceOnly",
    )
    .expect("Java instance field via instance receiver");
    assert_eq!(inst.owner, constants);
}

#[test]
fn maybe_emit_selected_receiver_coercion_respects_guards_and_member_vs_extension_nullability() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Target {\n\
             fun ping() {}\n\
         }\n\
         fun Target.nonNullExt() {}\n\
         fun Target?.nullableExt() {}\n\
         fun caller(t: Target) {\n\
             t.ping()\n\
             t.nonNullExt()\n\
             t.nullableExt()\n\
         }\n",
    );
    db.seal_workspace();

    // When KPlatformTypeCoercion is explicitly disabled, nothing is emitted.
    disable_platform_coercion(&mut db);
    {
        let target_off = resolve_class(db.db(), "p", "Target");
        let ping_off = ResolvedName::Member {
            owner: target_off,
            member_index: member_index_named(db.db(), target_off, "ping"),
        };
        let platform_off = applied_ty(db.db(), target_off, &[], Nullability::Unknown);
        let mut ctx_off = context_for(db.db(), sf, 3, 0);
        let ping_call = find_call_named(&ctx_off, "ping");
        maybe_emit_selected_receiver_coercion(
            &mut ctx_off,
            ping_call,
            &InferTy::Resolved(platform_off),
            &ping_off,
            None,
        );
        assert!(ctx_off.in_progress.diagnostics.is_empty());
    }

    // Enable KPlatformTypeCoercion and test every guard & dispatch path.
    enable_platform_coercion(&mut db);

    let file_id = sf.file_id(db.db());
    let target = resolve_class(db.db(), "p", "Target");
    let ping_name = ResolvedName::Member {
        owner: target,
        member_index: member_index_named(db.db(), target, "ping"),
    };
    let non_null_ext = ResolvedName::TopLevelFn {
        file: file_id,
        item_index: 1,
    };
    let nullable_ext = ResolvedName::TopLevelFn {
        file: file_id,
        item_index: 2,
    };

    let platform_ty = applied_ty(db.db(), target, &[], Nullability::Unknown);
    let not_null_ty = applied_ty(db.db(), target, &[], Nullability::NotNull);
    let nullable_ty = applied_ty(db.db(), target, &[], Nullability::Nullable);
    let warned_platform_ty = Type::new_with_warning(
        db.db(),
        TypeKind::Applied {
            base: target,
            args: Box::new([]),
            outer: None,
        },
        Nullability::Unknown,
        Some(WarningEnhancement {
            ty: not_null_ty,
            origin: WarningEnhancementOrigin::JavaAnnotation,
        }),
    );
    let mut ctx = context_for(db.db(), sf, 3, 0);
    let ping_call = find_call_named(&ctx, "ping");
    let non_null_call = find_call_named(&ctx, "nonNullExt");
    let nullable_call = find_call_named(&ctx, "nullableExt");

    // Non-resolved, NotNull, Nullable, or warning-enhanced platform receivers emit nothing.
    let fresh = ctx.table.fresh_var();
    maybe_emit_selected_receiver_coercion(&mut ctx, ping_call, &fresh, &ping_name, None);
    maybe_emit_selected_receiver_coercion(
        &mut ctx,
        ping_call,
        &InferTy::IntLiteral,
        &ping_name,
        None,
    );
    maybe_emit_selected_receiver_coercion(
        &mut ctx,
        ping_call,
        &InferTy::Resolved(not_null_ty),
        &ping_name,
        None,
    );
    maybe_emit_selected_receiver_coercion(
        &mut ctx,
        ping_call,
        &InferTy::Resolved(nullable_ty),
        &ping_name,
        None,
    );
    maybe_emit_selected_receiver_coercion(
        &mut ctx,
        ping_call,
        &InferTy::Resolved(warned_platform_ty),
        &ping_name,
        None,
    );
    assert!(ctx.in_progress.diagnostics.is_empty());

    // Nullable extension `Target?.nullableExt()` accepts null -> no coercion diagnostic!
    maybe_emit_selected_receiver_coercion(
        &mut ctx,
        nullable_call,
        &InferTy::Resolved(platform_ty),
        &nullable_ext,
        None,
    );
    assert!(ctx.in_progress.diagnostics.is_empty());

    // Non-null extension `Target.nonNullExt()` requires non-null -> emits KPlatformTypeCoercion!
    maybe_emit_selected_receiver_coercion(
        &mut ctx,
        non_null_call,
        &InferTy::Resolved(platform_ty),
        &non_null_ext,
        None,
    );
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KPlatformTypeCoercion
    );

    // Ordinary member dispatch `Target.ping()` always requires non-null -> emits KPlatformTypeCoercion!
    maybe_emit_selected_receiver_coercion(
        &mut ctx,
        ping_call,
        &InferTy::Resolved(platform_ty),
        &ping_name,
        None,
    );
    assert_eq!(ctx.in_progress.diagnostics.len(), 2);
    assert_eq!(
        ctx.in_progress.diagnostics[1].kind,
        DiagnosticKind::KPlatformTypeCoercion
    );
}

#[test]
fn maybe_emit_selected_receiver_coercion_substitutes_generic_extension_and_cls_subst() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Scope<A> {\n\
             fun A.scopedExt() {}\n\
         }\n\
         fun <T : Any> T.anyNonNullExt() {}\n\
         fun <T> T.anyNullableExt() {}\n\
         fun caller(s: String) {\n\
             s.anyNonNullExt()\n\
             s.anyNullableExt()\n\
             s.scopedExt()\n\
         }\n",
    );
    db.seal_workspace();
    enable_platform_coercion(&mut db);

    let file_id = sf.file_id(db.db());
    let scope_tid = resolve_class(db.db(), "p", "Scope");
    let str_tid = resolve_class(db.db(), "kotlin", "String");
    let platform_str = applied_ty(db.db(), str_tid, &[], Nullability::Unknown);
    let not_null_str = applied_ty(db.db(), str_tid, &[], Nullability::NotNull);
    let nullable_str = applied_ty(db.db(), str_tid, &[], Nullability::Nullable);

    let non_null_ext = ResolvedName::TopLevelFn {
        file: file_id,
        item_index: 1,
    };
    let nullable_ext = ResolvedName::TopLevelFn {
        file: file_id,
        item_index: 2,
    };
    let scoped_idx = member_index_named(db.db(), scope_tid, "scopedExt");
    let scoped_ext = ResolvedName::Member {
        owner: scope_tid,
        member_index: scoped_idx,
    };

    let mut ctx = context_for(db.db(), sf, 3, 0);
    let c_non_null = find_call_named(&ctx, "anyNonNullExt");
    let c_nullable = find_call_named(&ctx, "anyNullableExt");
    let c_scoped = find_call_named(&ctx, "scopedExt");

    // 1. Generic `<T>` (default bound `Any?`) WITHOUT `method_type_args` falls back to `receiver_solution`:
    //    platform `String!` solves `T` to `String!` (not NotNull) -> does NOT emit!
    maybe_emit_selected_receiver_coercion(
        &mut ctx,
        c_nullable,
        &InferTy::Resolved(platform_str),
        &nullable_ext,
        None,
    );
    assert!(ctx.in_progress.diagnostics.is_empty());

    // 2. Generic `<T : Any>` with `method_type_args` solving `T -> String` (NotNull) -> emits!
    let nn_cand = vlie_inference_context::state::Candidate::of(&ctx, &non_null_ext, Site::Declared)
        .expect("non-null ext cand");
    let nn_owner = nn_cand.type_params.as_ref().expect("tp").owner;
    ctx.in_progress
        .method_type_args
        .insert(c_non_null, (nn_owner, vec![not_null_str]));
    maybe_emit_selected_receiver_coercion(
        &mut ctx,
        c_non_null,
        &InferTy::Resolved(platform_str),
        &non_null_ext,
        None,
    );
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KPlatformTypeCoercion
    );

    // 3. Generic `<T>` with `method_type_args` solving `T -> String?` -> does NOT emit!
    let ext_cand =
        vlie_inference_context::state::Candidate::of(&ctx, &nullable_ext, Site::Declared)
            .expect("nullable ext cand");
    let ext_owner = ext_cand.type_params.as_ref().expect("tp").owner;
    ctx.in_progress
        .method_type_args
        .insert(c_nullable, (ext_owner, vec![nullable_str]));
    maybe_emit_selected_receiver_coercion(
        &mut ctx,
        c_nullable,
        &InferTy::Resolved(platform_str),
        &nullable_ext,
        None,
    );
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);

    // 4. Same `<T>` with `method_type_args` solving `T -> String` (NotNull) -> DOES emit!
    ctx.in_progress
        .method_type_args
        .insert(c_nullable, (ext_owner, vec![not_null_str]));
    maybe_emit_selected_receiver_coercion(
        &mut ctx,
        c_nullable,
        &InferTy::Resolved(platform_str),
        &nullable_ext,
        None,
    );
    assert_eq!(ctx.in_progress.diagnostics.len(), 2);

    // 5. Member extension `Scope<A>.scopedExt` with `cls_subst = (Scope, [String?])` -> does NOT emit!
    let mut cand_nullable_cls = make_candidate(
        scoped_ext.clone(),
        "scopedExt",
        Vec::new(),
        Type::new_unit(db.db()),
    );
    cand_nullable_cls.cls_subst = Some((scope_tid, vec![nullable_str]));
    maybe_emit_selected_receiver_coercion(
        &mut ctx,
        c_scoped,
        &InferTy::Resolved(platform_str),
        &scoped_ext,
        Some(&cand_nullable_cls),
    );
    assert_eq!(ctx.in_progress.diagnostics.len(), 2);

    // 6. Same member extension with `cls_subst = (Scope, [String])` (NotNull) -> DOES emit!
    let mut cand_non_null_cls = make_candidate(
        scoped_ext.clone(),
        "scopedExt",
        Vec::new(),
        Type::new_unit(db.db()),
    );
    cand_non_null_cls.cls_subst = Some((scope_tid, vec![not_null_str]));
    maybe_emit_selected_receiver_coercion(
        &mut ctx,
        c_scoped,
        &InferTy::Resolved(platform_str),
        &scoped_ext,
        Some(&cand_non_null_cls),
    );
    assert_eq!(ctx.in_progress.diagnostics.len(), 3);
    assert_eq!(
        ctx.in_progress.diagnostics[2].kind,
        DiagnosticKind::KPlatformTypeCoercion
    );

    // 7. Java context is always a no-op even when platform coercion is enabled.
    let mut db_j = TestDb::new();
    add_java_lang_stubs(&mut db_j);
    let (sf_j, _) = db_j.add_java("package j; public class C { void m() {} void use() { m(); } }");
    db_j.seal_workspace();
    enable_platform_coercion(&mut db_j);
    let c_tid = resolve_class(db_j.db(), "j", "C");
    let m_idx = member_index_named(db_j.db(), c_tid, "m");
    let mut ctx_j = ctx_for_member_named(db_j.db(), sf_j, 0, c_tid, "use");
    let call_j = find_call_named(&ctx_j, "m");
    maybe_emit_selected_receiver_coercion(
        &mut ctx_j,
        call_j,
        &InferTy::Resolved(applied_ty(db_j.db(), c_tid, &[], Nullability::Unknown)),
        &ResolvedName::Member {
            owner: c_tid,
            member_index: m_idx,
        },
        None,
    );
    assert!(ctx_j.in_progress.diagnostics.is_empty());
}
