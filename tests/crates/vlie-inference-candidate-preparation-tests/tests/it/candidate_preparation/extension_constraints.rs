// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `extends_its_type_parameter`, `extension_receiver_types`,
//! `extension_constraint`, `hidden_extensions_in_scope`, and `unfit_extension`.

use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::Expr;
use vlie_inference_candidate_preparation::candidate_preparation::{
    extends_its_type_parameter, extension_constraint, extension_receiver_types,
    hidden_extensions_in_scope, unfit_extension,
};
use vlie_inference_context::state::Site;
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TestDb;
use vlie_type_model::{InferTy, Nullability, Type, TypeArg, TypeKind};

use super::{applied_ty, ctx_for_member_named, find_call_named, kotlin_db, raw_ty, type_param_ty};
use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, context_for, find_all_exprs_sorted, find_expr,
    member_index_named, resolve_class,
};

#[test]
fn extends_its_type_parameter_distinguishes_bare_type_param_receivers() {
    let (db, sf) = kotlin_db(
        "package p\n\
         class Host<C> {\n\
             fun <T> T.memberTypeParam(): T = this\n\
             fun C.memberClassParam(): C = this\n\
             fun String.memberConcrete(): Int = 0\n\
             fun plainMethod() {}\n\
         }\n\
         fun <T> T.topTypeParam(): T = this\n\
         fun <T : Int> T.topBoundedParam(): Int = this\n\
         fun String.topConcrete(): Int = 0\n\
         fun <T> kotlin.collections.List<T>.topApplied(): T = this.get(0)\n\
         fun <T> topPlain(x: T): T = x\n\
         fun caller() {}\n",
    );
    let file_id = sf.file_id(db.db());
    let host = resolve_class(db.db(), "p", "Host");
    let ctx = context_for(db.db(), sf, 6, 0);

    let m_tp = ResolvedName::Member {
        owner: host,
        member_index: member_index_named(db.db(), host, "memberTypeParam"),
    };
    let m_cp = ResolvedName::Member {
        owner: host,
        member_index: member_index_named(db.db(), host, "memberClassParam"),
    };
    let m_conc = ResolvedName::Member {
        owner: host,
        member_index: member_index_named(db.db(), host, "memberConcrete"),
    };
    let m_plain = ResolvedName::Member {
        owner: host,
        member_index: member_index_named(db.db(), host, "plainMethod"),
    };

    assert!(extends_its_type_parameter(&ctx, &m_tp));
    assert!(extends_its_type_parameter(&ctx, &m_cp));
    assert!(!extends_its_type_parameter(&ctx, &m_conc));
    assert!(!extends_its_type_parameter(&ctx, &m_plain));

    // Top-level items: 0=Host, 1=topTypeParam, 2=topBoundedParam, 3=topConcrete, 4=topApplied, 5=topPlain.
    assert!(extends_its_type_parameter(
        &ctx,
        &ResolvedName::TopLevelFn {
            file: file_id,
            item_index: 1,
        }
    ));
    assert!(extends_its_type_parameter(
        &ctx,
        &ResolvedName::TopLevelFn {
            file: file_id,
            item_index: 2,
        }
    ));
    assert!(!extends_its_type_parameter(
        &ctx,
        &ResolvedName::TopLevelFn {
            file: file_id,
            item_index: 3,
        }
    ));
    assert!(!extends_its_type_parameter(
        &ctx,
        &ResolvedName::TopLevelFn {
            file: file_id,
            item_index: 4,
        }
    ));
    assert!(!extends_its_type_parameter(
        &ctx,
        &ResolvedName::TopLevelFn {
            file: file_id,
            item_index: 5,
        }
    ));
    assert!(!extends_its_type_parameter(&ctx, &ResolvedName::Type(host)));
}

#[test]
fn extension_receiver_types_handles_explicit_safe_var_literal_and_called_on() {
    let (db, sf) = kotlin_db(
        "package p\n\
         class Box<T>\n\
         fun <T> Box<T>.ext() {}\n\
         fun caller(b: Box<String>, nb: Box<String>?) {\n\
             b.ext()\n\
             nb?.ext()\n\
             val x = 1 + 2\n\
         }\n",
    );
    let file_id = sf.file_id(db.db());
    let box_tid = resolve_class(db.db(), "p", "Box");
    let str_ty = raw_ty(db.db(), resolve_class(db.db(), "kotlin", "String"));
    let int_tid = resolve_class(db.db(), "kotlin", "Int");
    let box_str = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let box_str_nullable = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(str_ty)],
        Nullability::Nullable,
    );

    let mut ctx = context_for(db.db(), sf, 2, 0);
    let ext_name = ResolvedName::TopLevelFn {
        file: file_id,
        item_index: 1,
    };
    let cand = vlie_inference_context::state::Candidate::of(&ctx, &ext_name, Site::Declared)
        .expect("extension candidate");
    let formal = cand.extended.expect("formal extension receiver");

    let ext_calls = find_all_exprs_sorted(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == "ext"),
    );
    assert_eq!(ext_calls.len(), 2);
    let Expr::Call {
        receiver: Some(recv0),
        ..
    } = ctx.bwsm.body.exprs[ext_calls[0]]
    else {
        panic!("expected explicit receiver");
    };
    let Expr::Call {
        receiver: Some(recv1),
        ..
    } = ctx.bwsm.body.exprs[ext_calls[1]]
    else {
        panic!("expected safe receiver");
    };
    let bin_op = find_expr(&ctx, |e| matches!(e, Expr::BinaryOp { .. }));

    // 1. Explicit resolved receiver.
    ctx.in_progress
        .record_expr(recv0, InferTy::Resolved(box_str));
    assert_eq!(
        extension_receiver_types(&ctx, &cand, ext_calls[0]),
        Some((formal, box_str))
    );

    // 2. Unsolved inference var receiver -> None.
    let fresh = ctx.table.fresh_var();
    ctx.in_progress.record_expr(recv0, fresh);
    assert!(extension_receiver_types(&ctx, &cand, ext_calls[0]).is_none());

    // 3. Literal receiver -> arg_type converts IntLiteral to kotlin.Int.
    ctx.in_progress.record_expr(recv0, InferTy::IntLiteral);
    let (f_lit, a_lit) =
        extension_receiver_types(&ctx, &cand, ext_calls[0]).expect("literal receiver");
    assert_eq!(f_lit, formal);
    assert!(matches!(
        a_lit.kind(db.db()),
        TypeKind::Applied { base, .. } if *base == int_tid
    ));

    // 4. Safe call (`nb?.ext()`) strips nullable receiver to non-null.
    ctx.in_progress
        .record_expr(recv1, InferTy::Resolved(box_str_nullable));
    let (f_safe, a_safe) =
        extension_receiver_types(&ctx, &cand, ext_calls[1]).expect("safe call receiver");
    assert_eq!(f_safe, formal);
    assert_eq!(a_safe.nullability(db.db()), Nullability::NotNull);

    // 5. Non-Call expr without `called_on` -> None; with `called_on` -> Some((formal, called_on)).
    assert!(extension_receiver_types(&ctx, &cand, bin_op).is_none());
    let mut with_called_on = cand.clone();
    with_called_on.called_on = Some(box_str);
    assert_eq!(
        extension_receiver_types(&ctx, &with_called_on, bin_op),
        Some((formal, box_str))
    );
    assert_eq!(
        extension_receiver_types(&ctx, &with_called_on, ext_calls[0]),
        Some((formal, box_str))
    );

    // 6. Candidate without `extended` -> None.
    let mut no_ext = cand.clone();
    no_ext.extended = None;
    assert!(extension_receiver_types(&ctx, &no_ext, ext_calls[0]).is_none());
}

#[test]
fn extension_receiver_types_resolves_implicit_receiver_for_bare_call() {
    let (db, sf) = kotlin_db(
        "package p\n\
         class Target\n\
         fun Target.ping() {}\n\
         fun Target.insideTarget() {\n\
             ping()\n\
         }\n\
         fun outside() {\n\
             ping()\n\
         }\n",
    );
    let file_id = sf.file_id(db.db());
    let target = resolve_class(db.db(), "p", "Target");
    let target_ty = raw_ty(db.db(), target);
    let ping_name = ResolvedName::TopLevelFn {
        file: file_id,
        item_index: 1,
    };

    let ctx_in = context_for(db.db(), sf, 2, 0);
    let call_in = find_call_named(&ctx_in, "ping");
    let cand_in = vlie_inference_context::state::Candidate::of(&ctx_in, &ping_name, Site::Declared)
        .expect("ping cand");
    let (formal, actual) =
        extension_receiver_types(&ctx_in, &cand_in, call_in).expect("implicit receiver");
    assert_eq!(formal, target_ty);
    assert_eq!(actual, target_ty);

    let ctx_out = context_for(db.db(), sf, 3, 0);
    let call_out = find_call_named(&ctx_out, "ping");
    let cand_out =
        vlie_inference_context::state::Candidate::of(&ctx_out, &ping_name, Site::Declared)
            .expect("ping cand");
    assert!(extension_receiver_types(&ctx_out, &cand_out, call_out).is_none());
}

#[test]
fn extension_constraint_requires_type_params_and_captures_projected_receiver() {
    let (db, sf) = kotlin_db(
        "package p\n\
         class Box<T>\n\
         fun <T> Box<T>.inspect() {}\n\
         fun Box<String>.plain() {}\n\
         fun caller(b: Box<out String>, raw: Box<String>) {\n\
             b.inspect()\n\
             raw.plain()\n\
         }\n",
    );
    let file_id = sf.file_id(db.db());
    let box_tid = resolve_class(db.db(), "p", "Box");
    let str_ty = raw_ty(db.db(), resolve_class(db.db(), "kotlin", "String"));
    let box_out_str = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Covariant(str_ty)],
        Nullability::NotNull,
    );

    let mut ctx = context_for(db.db(), sf, 3, 0);
    let inspect_name = ResolvedName::TopLevelFn {
        file: file_id,
        item_index: 1,
    };
    let plain_name = ResolvedName::TopLevelFn {
        file: file_id,
        item_index: 2,
    };
    let inspect_cand =
        vlie_inference_context::state::Candidate::of(&ctx, &inspect_name, Site::Declared)
            .expect("generic inspect cand");
    let plain_cand =
        vlie_inference_context::state::Candidate::of(&ctx, &plain_name, Site::Declared)
            .expect("non-generic plain cand");

    let inspect_call = find_call_named(&ctx, "inspect");
    let plain_call = find_call_named(&ctx, "plain");
    let Expr::Call {
        receiver: Some(inspect_recv),
        ..
    } = ctx.bwsm.body.exprs[inspect_call]
    else {
        panic!("expected receiver");
    };
    let Expr::Call {
        receiver: Some(plain_recv),
        ..
    } = ctx.bwsm.body.exprs[plain_call]
    else {
        panic!("expected receiver");
    };
    ctx.in_progress
        .record_expr(inspect_recv, InferTy::Resolved(box_out_str));
    ctx.in_progress
        .record_expr(plain_recv, InferTy::Resolved(box_out_str));

    // Non-generic candidate (`type_params == None`) -> None.
    assert!(extension_constraint(&ctx, &plain_cand, plain_call).is_none());

    // Generic candidate with projected `Box<out String>` captures the wildcard at ExtensionReceiver!
    let (formal, captured) =
        extension_constraint(&ctx, &inspect_cand, inspect_call).expect("extension constraint");
    assert_eq!(formal, inspect_cand.extended.expect("formal"));
    assert!(captured.has_transient_capture(db.db()));

    // When `formal == actual`, capture is skipped and `actual` is returned unchanged.
    ctx.in_progress
        .record_expr(inspect_recv, InferTy::Resolved(formal));
    let (f_same, a_same) =
        extension_constraint(&ctx, &inspect_cand, inspect_call).expect("identical receiver");
    assert_eq!(f_same, formal);
    assert_eq!(a_same, formal);
}

#[test]
fn hidden_extensions_in_scope_finds_private_cross_file_extension_and_filters_receiver() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    let (_sf_def, _) = db.add_kotlin(
        "package p\n\
         open class Animal\n\
         class Dog : Animal()\n\
         class Car\n\
         class Broken : MissingParent()\n\
         private fun Animal.secret() {}\n\
         private fun Car.carOnly() {}\n\
         private fun plainSecret() {}\n",
    );
    let (sf_use, _) = db.add_kotlin(
        "package p\n\
         fun caller(d: Dog, c: Car, b: Broken) {\n\
             d.secret()\n\
         }\n",
    );
    db.seal_workspace();

    let dog = resolve_class(db.db(), "p", "Dog");
    let car = resolve_class(db.db(), "p", "Car");
    let broken = resolve_class(db.db(), "p", "Broken");
    let dog_ty = raw_ty(db.db(), dog);
    let car_ty = raw_ty(db.db(), car);
    let broken_ty = raw_ty(db.db(), broken);
    let ctx = context_for(db.db(), sf_use, 0, 0);
    let call_id = find_call_named(&ctx, "secret");

    // `Dog : Animal` matches `private fun Animal.secret()` in the other file!
    let found_dog = hidden_extensions_in_scope(&ctx, call_id, "secret", dog_ty);
    assert_eq!(found_dog.len(), 1);

    // `Car` does not match `Animal.secret`.
    assert!(hidden_extensions_in_scope(&ctx, call_id, "secret", car_ty).is_empty());

    // `Car` matches `private fun Car.carOnly()`, `Dog` does not.
    assert_eq!(
        hidden_extensions_in_scope(&ctx, call_id, "carOnly", car_ty).len(),
        1
    );
    assert!(hidden_extensions_in_scope(&ctx, call_id, "carOnly", dog_ty).is_empty());

    // Non-extension `private fun plainSecret()` is never returned.
    assert!(hidden_extensions_in_scope(&ctx, call_id, "plainSecret", dog_ty).is_empty());

    // Unknown name returns empty.
    assert!(hidden_extensions_in_scope(&ctx, call_id, "noSuchExt", dog_ty).is_empty());

    // Receivers whose members aren't all known (`Broken`, `Error`, `TypeParam`) return empty!
    assert!(hidden_extensions_in_scope(&ctx, call_id, "secret", broken_ty).is_empty());
    assert!(
        hidden_extensions_in_scope(&ctx, call_id, "secret", Type::new_error(db.db())).is_empty()
    );
    assert!(
        hidden_extensions_in_scope(&ctx, call_id, "secret", type_param_ty(db.db(), dog, 0))
            .is_empty()
    );
}

#[test]
fn unfit_extension_distinguishes_no_receiver_wrong_receiver_matching_and_non_extension() {
    let (db, sf) = kotlin_db(
        "package p\n\
         class Foo\n\
         class Bar {\n\
             fun insideBar() {\n\
                 fooExt()\n\
             }\n\
         }\n\
         fun Foo.fooExt() {}\n\
         fun plainFn() {}\n\
         fun Foo.insideFoo() {\n\
             fooExt()\n\
         }\n\
         fun noReceiver() {\n\
             fooExt()\n\
         }\n",
    );
    let file_id = sf.file_id(db.db());
    let bar = resolve_class(db.db(), "p", "Bar");
    let foo_ext = ResolvedName::TopLevelFn {
        file: file_id,
        item_index: 2,
    };
    let plain_fn = ResolvedName::TopLevelFn {
        file: file_id,
        item_index: 3,
    };

    // 1. Inside `fun Foo.insideFoo()`: matching implicit receiver -> None.
    let ctx_foo = context_for(db.db(), sf, 4, 0);
    let call_foo = find_call_named(&ctx_foo, "fooExt");
    assert!(unfit_extension(&ctx_foo, call_foo, &foo_ext).is_none());

    // 2. Non-extension function -> None everywhere.
    assert!(unfit_extension(&ctx_foo, call_foo, &plain_fn).is_none());

    // 3. Top-level `fun noReceiver()`: no implicit receivers -> KUnresolvedReference.
    let ctx_none = context_for(db.db(), sf, 5, 0);
    let call_none = find_call_named(&ctx_none, "fooExt");
    assert_eq!(
        unfit_extension(&ctx_none, call_none, &foo_ext),
        Some(DiagnosticKind::KUnresolvedReference)
    );
    assert!(unfit_extension(&ctx_none, call_none, &plain_fn).is_none());

    // 4. Inside `class Bar`: implicit receiver `Bar` exists but doesn't fit `Foo`.
    let ctx_bar = ctx_for_member_named(db.db(), sf, 1, bar, "insideBar");
    let call_bar = find_call_named(&ctx_bar, "fooExt");
    assert_eq!(
        unfit_extension(&ctx_bar, call_bar, &foo_ext),
        Some(DiagnosticKind::KUnresolvedReferenceWrongReceiver)
    );
}
