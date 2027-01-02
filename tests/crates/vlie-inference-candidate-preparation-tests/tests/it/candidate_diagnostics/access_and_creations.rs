// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `report_inaccessible_creation` and inaccessible-overload folding
//! (`access_verdict` and `report_inaccessible_beside_inapplicable`) across compact
//! and verbose diagnostic modes, diamonds, unknown types, and later-phase accessible winners.

use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_inference_candidate_preparation::candidate_diagnostics::{
    diagnose_call_application, report_inaccessible_creation,
};
use vlie_inference_context::state::{Applicability, CallArguments, CallSelection};
use vlie_inference_overload_applicability::overload_selection::CallSelectionOps as _;
use vlie_inference_receiver_lookup::overload_inputs::InaccessibleCreation;
use vlie_item_tree::{CONSTRUCTOR_NAME, Visibility};
use vlie_type_model::{InferTy, PrimitiveType, Type, TypeArg};

use super::{
    candidates_at_site, diag_kinds, find_call, find_new, java_class_ty, java_generic_ty,
    java_multi_db, member_names_for, receiver_site,
};
use crate::common;

#[test]
fn report_inaccessible_creation_returns_false_when_no_constructor_applies() {
    let (db, sfs) = java_multi_db(
        &[
            "package lib;\n\
             public class Secret {\n\
                 private Secret(String s) {}\n\
             }\n",
            "package app;\n\
             import lib.Secret;\n\
             public class Client {\n\
                 void caller() { new Secret(42); }\n\
             }\n",
        ],
        false,
    );
    let secret = common::resolve_class(db.db(), "lib", "Secret");
    let client = common::resolve_class(db.db(), "app", "Client");
    let caller_idx = common::member_index_named(db.db(), client, "caller");
    let mut ctx = common::context_for(db.db(), sfs[1], 0, caller_idx);
    let (new_expr, args) = find_new(&ctx);
    let cands = member_names_for(db.db(), secret, CONSTRUCTOR_NAME);
    let secret_ty = java_class_ty(db.db(), "lib", "Secret");
    let lists = candidates_at_site(&ctx, &cands, receiver_site(secret_ty));
    let arg_tys = [InferTy::IntLiteral];
    let sel = CallSelection::of_candidates(&ctx, lists, &arg_tys, &args, &[]);
    let creation = InaccessibleCreation {
        class: secret,
        class_name: SmolStr::new("Secret"),
        visibility: Visibility::Private,
        diamond: false,
    };
    let reported =
        report_inaccessible_creation(&mut ctx, new_expr, &creation, &sel, &args, &arg_tys);
    assert!(!reported);
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn report_inaccessible_creation_emits_j04001_for_lone_applicable_constructor() {
    let (db, sfs) = java_multi_db(
        &[
            "package lib;\n\
             public class Secret {\n\
                 private Secret(String s) {}\n\
             }\n",
            "package app;\n\
             import lib.Secret;\n\
             public class Client {\n\
                 void caller() { new Secret(\"hi\"); }\n\
             }\n",
        ],
        false,
    );
    let secret = common::resolve_class(db.db(), "lib", "Secret");
    let client = common::resolve_class(db.db(), "app", "Client");
    let caller_idx = common::member_index_named(db.db(), client, "caller");
    let mut ctx = common::context_for(db.db(), sfs[1], 0, caller_idx);
    let (new_expr, args) = find_new(&ctx);
    let cands = member_names_for(db.db(), secret, CONSTRUCTOR_NAME);
    let secret_ty = java_class_ty(db.db(), "lib", "Secret");
    let lists = candidates_at_site(&ctx, &cands, receiver_site(secret_ty));
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let arg_tys = [InferTy::Resolved(str_ty)];
    let sel = CallSelection::of_candidates(&ctx, lists, &arg_tys, &args, &[]);
    let creation = InaccessibleCreation {
        class: secret,
        class_name: SmolStr::new("Secret"),
        visibility: Visibility::Private,
        diamond: false,
    };
    let reported =
        report_inaccessible_creation(&mut ctx, new_expr, &creation, &sel, &args, &arg_tys);
    assert!(reported);
    assert_eq!(diag_kinds(&ctx), vec![DiagnosticKind::InaccessibleMember]);
    assert_eq!(ctx.in_progress.diagnostics[0].args[0].as_str(), "Secret()");
}

#[test]
fn report_inaccessible_creation_distinguishes_compact_lone_from_verbose_folded() {
    let files = [
        "package lib;\n\
         public class Secret {\n\
             private Secret(String s) {}\n\
             private Secret(String a, String b) {}\n\
         }\n",
        "package app;\n\
         import lib.Secret;\n\
         public class Client {\n\
             void caller() { new Secret(\"hi\"); }\n\
         }\n",
    ];
    // Compact mode compares only same-arity constructors -> 1 == 1 -> Lone (InaccessibleMember).
    let (db_c, sfs_c) = java_multi_db(&files, false);
    let secret_c = common::resolve_class(db_c.db(), "lib", "Secret");
    let client_c = common::resolve_class(db_c.db(), "app", "Client");
    let caller_c = common::member_index_named(db_c.db(), client_c, "caller");
    let mut ctx_c = common::context_for(db_c.db(), sfs_c[1], 0, caller_c);
    let (new_c, args_c) = find_new(&ctx_c);
    let cands_c = member_names_for(db_c.db(), secret_c, CONSTRUCTOR_NAME);
    let lists_c = candidates_at_site(
        &ctx_c,
        &cands_c,
        receiver_site(java_class_ty(db_c.db(), "lib", "Secret")),
    );
    let tys_c = [InferTy::Resolved(java_class_ty(
        db_c.db(),
        "java.lang",
        "String",
    ))];
    let sel_c = CallSelection::of_candidates(&ctx_c, lists_c, &tys_c, &args_c, &[]);
    let creation_c = InaccessibleCreation {
        class: secret_c,
        class_name: SmolStr::new("Secret"),
        visibility: Visibility::Private,
        diamond: false,
    };
    assert!(report_inaccessible_creation(
        &mut ctx_c,
        new_c,
        &creation_c,
        &sel_c,
        &args_c,
        &tys_c,
    ));
    assert_eq!(diag_kinds(&ctx_c), vec![DiagnosticKind::InaccessibleMember]);

    // Verbose mode compares all constructors (2 != 1) -> Folded (NoApplicableOverload).
    let (db_v, sfs_v) = java_multi_db(&files, true);
    let secret_v = common::resolve_class(db_v.db(), "lib", "Secret");
    let client_v = common::resolve_class(db_v.db(), "app", "Client");
    let caller_v = common::member_index_named(db_v.db(), client_v, "caller");
    let mut ctx_v = common::context_for(db_v.db(), sfs_v[1], 0, caller_v);
    let (new_v, args_v) = find_new(&ctx_v);
    let cands_v = member_names_for(db_v.db(), secret_v, CONSTRUCTOR_NAME);
    let lists_v = candidates_at_site(
        &ctx_v,
        &cands_v,
        receiver_site(java_class_ty(db_v.db(), "lib", "Secret")),
    );
    let tys_v = [InferTy::Resolved(java_class_ty(
        db_v.db(),
        "java.lang",
        "String",
    ))];
    let sel_v = CallSelection::of_candidates(&ctx_v, lists_v, &tys_v, &args_v, &[]);
    let creation_v = InaccessibleCreation {
        class: secret_v,
        class_name: SmolStr::new("Secret"),
        visibility: Visibility::Private,
        diamond: false,
    };
    assert!(report_inaccessible_creation(
        &mut ctx_v,
        new_v,
        &creation_v,
        &sel_v,
        &args_v,
        &tys_v,
    ));
    assert_eq!(
        diag_kinds(&ctx_v),
        vec![DiagnosticKind::NoApplicableOverload]
    );
}

#[test]
fn report_inaccessible_creation_folds_same_arity_siblings_to_j11002_and_j10001_for_diamond() {
    let (db, sfs) = java_multi_db(
        &[
            "package lib;\n\
             public class Box<T> {\n\
                 private Box(String s) {}\n\
                 private Box(Integer i) {}\n\
             }\n",
            "package app;\n\
             import lib.Box;\n\
             public class Client {\n\
                 void caller() {\n\
                     new Box<String>(\"a\");\n\
                     new Box<>(\"b\");\n\
                 }\n\
             }\n",
        ],
        false,
    );
    let box_tid = common::resolve_class(db.db(), "lib", "Box");
    let client = common::resolve_class(db.db(), "app", "Client");
    let caller_idx = common::member_index_named(db.db(), client, "caller");
    let mut ctx = common::context_for(db.db(), sfs[1], 0, caller_idx);
    let news =
        common::find_all_exprs_sorted(&ctx, |e| matches!(e, vlie_hir_queries::Expr::New { .. }));
    assert_eq!(news.len(), 2);

    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let box_str = java_generic_ty(db.db(), "lib", "Box", &[TypeArg::Invariant(str_ty)]);
    let cands = member_names_for(db.db(), box_tid, CONSTRUCTOR_NAME);

    let args0 = match &ctx.bwsm.body.exprs[news[0]] {
        vlie_hir_queries::Expr::New { args, .. } => args.to_vec(),
        _ => unreachable!(),
    };
    let lists0 = candidates_at_site(&ctx, &cands, receiver_site(box_str));
    let tys = [InferTy::Resolved(str_ty)];
    let sel0 = CallSelection::of_candidates(&ctx, lists0, &tys, &args0, &[]);
    let plain = InaccessibleCreation {
        class: box_tid,
        class_name: SmolStr::new("Box"),
        visibility: Visibility::Private,
        diamond: false,
    };
    assert!(report_inaccessible_creation(
        &mut ctx, news[0], &plain, &sel0, &args0, &tys,
    ));

    let args1 = match &ctx.bwsm.body.exprs[news[1]] {
        vlie_hir_queries::Expr::New { args, .. } => args.to_vec(),
        _ => unreachable!(),
    };
    let lists1 = candidates_at_site(&ctx, &cands, receiver_site(box_str));
    let sel1 = CallSelection::of_candidates(&ctx, lists1, &tys, &args1, &[]);
    let diamond = InaccessibleCreation {
        class: box_tid,
        class_name: SmolStr::new("Box"),
        visibility: Visibility::Private,
        diamond: true,
    };
    assert!(report_inaccessible_creation(
        &mut ctx, news[1], &diamond, &sel1, &args1, &tys,
    ));

    assert_eq!(
        diag_kinds(&ctx),
        vec![
            DiagnosticKind::NoApplicableOverload,
            DiagnosticKind::DiamondInferenceFailure,
        ]
    );
}

#[test]
fn report_inaccessible_creation_with_error_arg_checks_applicable_candidate_fallback() {
    let (db, sfs) = java_multi_db(
        &[
            "package lib;\n\
             public class Secret {\n\
                 private Secret(String s) {}\n\
             }\n",
            "package app;\n\
             import lib.Secret;\n\
             public class Client {\n\
                 void caller() {\n\
                     new Secret(missing);\n\
                     new Secret(missing, missing);\n\
                 }\n\
             }\n",
        ],
        false,
    );
    let secret = common::resolve_class(db.db(), "lib", "Secret");
    let client = common::resolve_class(db.db(), "app", "Client");
    let caller_idx = common::member_index_named(db.db(), client, "caller");
    let mut ctx = common::context_for(db.db(), sfs[1], 0, caller_idx);
    let news =
        common::find_all_exprs_sorted(&ctx, |e| matches!(e, vlie_hir_queries::Expr::New { .. }));
    assert_eq!(news.len(), 2);

    let cands = member_names_for(db.db(), secret, CONSTRUCTOR_NAME);
    let secret_ty = java_class_ty(db.db(), "lib", "Secret");
    let creation = InaccessibleCreation {
        class: secret,
        class_name: SmolStr::new("Secret"),
        visibility: Visibility::Private,
        diamond: false,
    };

    // 1 arg of Error type -> access_verdict is None, selection.applicable_candidate() is Some -> J04001.
    let args0 = match &ctx.bwsm.body.exprs[news[0]] {
        vlie_hir_queries::Expr::New { args, .. } => args.to_vec(),
        _ => unreachable!(),
    };
    let lists0 = candidates_at_site(&ctx, &cands, receiver_site(secret_ty));
    let tys0 = [ctx.error_ty()];
    let sel0 = CallSelection::of_candidates(&ctx, lists0, &tys0, &args0, &[]);
    assert!(sel0.applicable_candidate().is_some());
    assert!(report_inaccessible_creation(
        &mut ctx, news[0], &creation, &sel0, &args0, &tys0,
    ));
    assert_eq!(diag_kinds(&ctx), vec![DiagnosticKind::InaccessibleMember]);

    // 2 args of Error type -> access_verdict is None, selection.applicable_candidate() is None -> false.
    let args1 = match &ctx.bwsm.body.exprs[news[1]] {
        vlie_hir_queries::Expr::New { args, .. } => args.to_vec(),
        _ => unreachable!(),
    };
    let lists1 = candidates_at_site(&ctx, &cands, receiver_site(secret_ty));
    let tys1 = [ctx.error_ty(), ctx.error_ty()];
    let sel1 = CallSelection::of_candidates(&ctx, lists1, &tys1, &args1, &[]);
    assert!(sel1.applicable_candidate().is_none());
    assert!(!report_inaccessible_creation(
        &mut ctx, news[1], &creation, &sel1, &args1, &tys1,
    ));
    assert_eq!(diag_kinds(&ctx), vec![DiagnosticKind::InaccessibleMember]);
}

#[test]
fn inaccessible_beside_inapplicable_withdraws_j04001_and_emits_j11002() {
    let (db, sfs) = java_multi_db(
        &[
            "package lib;\n\
             public class Service {\n\
                 private void send(String s) {}\n\
                 public void send(Integer n) {}\n\
             }\n",
            "package app;\n\
             import lib.Service;\n\
             public class Client {\n\
                 void caller(Service svc) { svc.send(\"hello\"); }\n\
             }\n",
        ],
        false,
    );
    let svc = common::resolve_class(db.db(), "lib", "Service");
    let client = common::resolve_class(db.db(), "app", "Client");
    let caller_idx = common::member_index_named(db.db(), client, "caller");
    let mut ctx = common::context_for(db.db(), sfs[1], 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "send");
    let cands = member_names_for(db.db(), svc, "send");
    let svc_ty = java_class_ty(db.db(), "lib", "Service");
    let lists = candidates_at_site(&ctx, &cands, receiver_site(svc_ty));
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let arg_tys = [InferTy::Resolved(str_ty)];
    let sel = CallSelection::of_candidates(&ctx, lists, &arg_tys, &args, &[]);
    assert!(!sel.chose_accessible());

    // Pre-populate an InaccessibleMember diagnostic at call_expr's range AND an unrelated one.
    let call_range = ctx.expr_diagnostic_range(call_expr);
    let other_range = ctx.expr_diagnostic_range(args[0]);
    ctx.in_progress.diagnostics.push(Diagnostic::with_args(
        DiagnosticKind::InaccessibleMember,
        call_range,
        [
            SmolStr::new("send"),
            SmolStr::new("private"),
            SmolStr::new("Service"),
        ],
    ));
    ctx.in_progress.diagnostics.push(Diagnostic::with_args(
        DiagnosticKind::InaccessibleMember,
        other_range,
        [
            SmolStr::new("unrelated"),
            SmolStr::new("private"),
            SmolStr::new("Other"),
        ],
    ));

    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "send",
        &cands,
        &sel,
        &CallArguments {
            exprs: &args,
            types: &arg_tys,
        },
        None,
    );
    assert_eq!(diag.applicability, Applicability::NoneApplies);
    assert_eq!(
        diag_kinds(&ctx),
        vec![
            DiagnosticKind::InaccessibleMember,
            DiagnosticKind::NoApplicableOverload,
        ]
    );
    // The unrelated diagnostic at `other_range` stayed; the one at `call_range` was withdrawn.
    assert_eq!(ctx.in_progress.diagnostics[0].range, other_range);
}

#[test]
fn inaccessible_none_applies_withdraws_j04001_and_diagnoses_arguments() {
    let (db, sfs) = java_multi_db(
        &[
            "package lib;\n\
             public class Service {\n\
                 private void send(String s) {}\n\
                 public void send(Integer n) {}\n\
             }\n",
            "package app;\n\
             import lib.Service;\n\
             public class Client {\n\
                 void caller(Service svc) { svc.send(true); }\n\
             }\n",
        ],
        false,
    );
    let svc = common::resolve_class(db.db(), "lib", "Service");
    let client = common::resolve_class(db.db(), "app", "Client");
    let caller_idx = common::member_index_named(db.db(), client, "caller");
    let mut ctx = common::context_for(db.db(), sfs[1], 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "send");
    let cands = member_names_for(db.db(), svc, "send");
    let svc_ty = java_class_ty(db.db(), "lib", "Service");
    let lists = candidates_at_site(&ctx, &cands, receiver_site(svc_ty));
    let bool_ty = common::prim_ty(db.db(), PrimitiveType::Boolean);
    let arg_tys = [InferTy::Resolved(bool_ty)];
    let sel = CallSelection::of_candidates(&ctx, lists, &arg_tys, &args, &[]);

    let call_range = ctx.expr_diagnostic_range(call_expr);
    ctx.in_progress.diagnostics.push(Diagnostic::with_args(
        DiagnosticKind::InaccessibleMember,
        call_range,
        [
            SmolStr::new("send"),
            SmolStr::new("private"),
            SmolStr::new("Service"),
        ],
    ));

    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "send",
        &cands,
        &sel,
        &CallArguments {
            exprs: &args,
            types: &arg_tys,
        },
        None,
    );
    assert_eq!(diag.applicability, Applicability::NoneApplies);
    // InaccessibleMember withdrawn, and normal diagnosis emits NoApplicableOverload.
    assert_eq!(diag_kinds(&ctx), vec![DiagnosticKind::NoApplicableOverload]);
}

#[test]
fn lone_inaccessible_applicable_method_keeps_existing_j04001_diagnostic() {
    let (db, sfs) = java_multi_db(
        &[
            "package lib;\n\
             public class Service {\n\
                 private void send(String s) {}\n\
                 public void send(String a, String b) {}\n\
             }\n",
            "package app;\n\
             import lib.Service;\n\
             public class Client {\n\
                 void caller(Service svc) { svc.send(\"onlyOne\"); }\n\
             }\n",
        ],
        false,
    );
    let svc = common::resolve_class(db.db(), "lib", "Service");
    let client = common::resolve_class(db.db(), "app", "Client");
    let caller_idx = common::member_index_named(db.db(), client, "caller");
    let mut ctx = common::context_for(db.db(), sfs[1], 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "send");
    let cands = member_names_for(db.db(), svc, "send");
    let svc_ty = java_class_ty(db.db(), "lib", "Service");
    let lists = candidates_at_site(&ctx, &cands, receiver_site(svc_ty));
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let arg_tys = [InferTy::Resolved(str_ty)];
    let sel = CallSelection::of_candidates(&ctx, lists, &arg_tys, &args, &[]);

    let call_range = ctx.expr_diagnostic_range(call_expr);
    ctx.in_progress.diagnostics.push(Diagnostic::with_args(
        DiagnosticKind::InaccessibleMember,
        call_range,
        [
            SmolStr::new("send"),
            SmolStr::new("private"),
            SmolStr::new("Service"),
        ],
    ));

    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "send",
        &cands,
        &sel,
        &CallArguments {
            exprs: &args,
            types: &arg_tys,
        },
        None,
    );
    assert_eq!(diag.applicability, Applicability::Applies);
    assert!(diag.selected.is_some());
    assert_eq!(diag_kinds(&ctx), vec![DiagnosticKind::InaccessibleMember]);
}

#[test]
fn accessible_candidate_applying_in_later_phase_prevents_inaccessible_folding() {
    let (db, sfs) = java_multi_db(
        &[
            "package lib;\n\
             public class Service {\n\
                 private void take(int x) {}\n\
                 public void take(Integer x) {}\n\
             }\n",
            "package app;\n\
             import lib.Service;\n\
             public class Client {\n\
                 void caller(Service svc) { svc.take(1); }\n\
             }\n",
        ],
        false,
    );
    let svc = common::resolve_class(db.db(), "lib", "Service");
    let client = common::resolve_class(db.db(), "app", "Client");
    let caller_idx = common::member_index_named(db.db(), client, "caller");
    let mut ctx = common::context_for(db.db(), sfs[1], 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "take");
    let cands = member_names_for(db.db(), svc, "take");
    let svc_ty = java_class_ty(db.db(), "lib", "Service");
    let lists = candidates_at_site(&ctx, &cands, receiver_site(svc_ty));
    let arg_tys = [InferTy::IntLiteral];
    // Manually simulate a selection that did NOT set `accessible` (chose_accessible == false)
    // so `report_inaccessible_beside_inapplicable` evaluates `accessible_applies`.
    let sel = CallSelection {
        lists,
        accessible: None,
        type_args: Vec::new(),
        pertinent: vec![common::prim_ty(db.db(), PrimitiveType::Int)],
        applicable: Some((vlie_inference_context::state::Phase::Strict, vec![0])),
        best: Some(0),
        has_unique_best: true,
        undecided: false,
    };
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "take",
        &cands,
        &sel,
        &CallArguments {
            exprs: &args,
            types: &arg_tys,
        },
        None,
    );
    assert_eq!(diag.applicability, Applicability::Applies);
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn report_inaccessible_creation_handles_error_parameter_type_on_constructor() {
    let (db, sfs) = java_multi_db(
        &[
            "package lib;\n\
             public class Broken {\n\
                 private Broken(MissingType m) {}\n\
             }\n",
            "package app;\n\
             import lib.Broken;\n\
             public class Client {\n\
                 void caller() { new Broken(null); }\n\
             }\n",
        ],
        false,
    );
    let broken = common::resolve_class(db.db(), "lib", "Broken");
    let client = common::resolve_class(db.db(), "app", "Client");
    let caller_idx = common::member_index_named(db.db(), client, "caller");
    let mut ctx = common::context_for(db.db(), sfs[1], 0, caller_idx);
    let (new_expr, args) = find_new(&ctx);
    let cands = member_names_for(db.db(), broken, CONSTRUCTOR_NAME);
    let broken_ty = java_class_ty(db.db(), "lib", "Broken");
    let lists = candidates_at_site(&ctx, &cands, receiver_site(broken_ty));
    let null_ty = Type::new_never(db.db(), vlie_type_model::Nullability::Nullable);
    let arg_tys = [InferTy::Resolved(null_ty)];
    let sel = CallSelection::of_candidates(&ctx, lists, &arg_tys, &args, &[]);
    let creation = InaccessibleCreation {
        class: broken,
        class_name: SmolStr::new("Broken"),
        visibility: Visibility::Private,
        diamond: false,
    };
    let reported =
        report_inaccessible_creation(&mut ctx, new_expr, &creation, &sel, &args, &arg_tys);
    assert!(reported);
    assert_eq!(diag_kinds(&ctx), vec![DiagnosticKind::InaccessibleMember]);
}
