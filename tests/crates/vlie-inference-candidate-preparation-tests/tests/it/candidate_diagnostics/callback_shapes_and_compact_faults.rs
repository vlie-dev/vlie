// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `callback_shapes_fit`, lambda arity faults (`J08026`, `J11003`, `J11002`,
//! `J11015`), and exact method-reference parameter-type faults (`J08010`, `J11003`,
//! `J11002`, `J11015`) across compact and verbose modes.

use vlie_diagnostics::DiagnosticKind;
use vlie_inference_candidate_preparation::candidate_diagnostics::{
    callback_shapes_fit, diagnose_call_application,
};
use vlie_inference_context::state::{Applicability, CallArguments, CallSelection, Site};
use vlie_inference_overload_applicability::overload_selection::CallSelectionOps as _;
use vlie_item_tree::CONSTRUCTOR_NAME;

use super::{
    candidates_at_site, diag_kinds, find_call, find_new, find_new_anon, java_class_ty, java_db,
    java_db_verbose, member_names_for, receiver_site, register_method_ref_site,
};
use crate::common;

#[test]
fn callback_shapes_fit_accepts_non_functional_arguments() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             void f(int x, String s) {}\n\
             void caller() { f(1, \"hi\"); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (_call, args) = find_call(&ctx, "f");
    let cands = member_names_for(db.db(), a, "f");
    let lists = candidates_at_site(&ctx, &cands, Site::ImplicitSelf);
    assert!(callback_shapes_fit(
        &ctx,
        &lists[0],
        &lists[0].params,
        &args
    ));
}

#[test]
fn callback_shapes_fit_distinguishes_matching_and_mismatched_lambda_arities() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.function.BiFunction;\n\
         import java.util.function.Consumer;\n\
         import java.util.function.Supplier;\n\
         class A {\n\
             void takeZero(Runnable r) {}\n\
             void takeOne(Consumer<String> c) {}\n\
             void takeTwo(BiFunction<String, Integer, String> fn) {}\n\
             void takeSupplier(Supplier<String> s) {}\n\
             void caller() {\n\
                 takeZero(() -> {});\n\
                 takeOne(x -> {});\n\
                 takeTwo((x, y) -> \"ok\");\n\
                 takeSupplier(() -> \"ok\");\n\
             }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let ctx = common::context_for(db.db(), sf, 0, caller_idx);

    let (_, zero_args) = find_call(&ctx, "takeZero");
    let (_, one_args) = find_call(&ctx, "takeOne");
    let (_, two_args) = find_call(&ctx, "takeTwo");
    let (_, sup_args) = find_call(&ctx, "takeSupplier");

    let zero_cand = candidates_at_site(
        &ctx,
        &member_names_for(db.db(), a, "takeZero"),
        Site::ImplicitSelf,
    );
    let one_cand = candidates_at_site(
        &ctx,
        &member_names_for(db.db(), a, "takeOne"),
        Site::ImplicitSelf,
    );
    let two_cand = candidates_at_site(
        &ctx,
        &member_names_for(db.db(), a, "takeTwo"),
        Site::ImplicitSelf,
    );
    let sup_cand = candidates_at_site(
        &ctx,
        &member_names_for(db.db(), a, "takeSupplier"),
        Site::ImplicitSelf,
    );

    assert!(callback_shapes_fit(
        &ctx,
        &zero_cand[0],
        &zero_cand[0].params,
        &zero_args
    ));
    assert!(callback_shapes_fit(
        &ctx,
        &one_cand[0],
        &one_cand[0].params,
        &one_args
    ));
    assert!(callback_shapes_fit(
        &ctx,
        &two_cand[0],
        &two_cand[0].params,
        &two_args
    ));
    assert!(callback_shapes_fit(
        &ctx,
        &sup_cand[0],
        &sup_cand[0].params,
        &sup_args
    ));

    // Cross-arity mismatches must return false.
    assert!(!callback_shapes_fit(
        &ctx,
        &zero_cand[0],
        &zero_cand[0].params,
        &one_args
    ));
    assert!(!callback_shapes_fit(
        &ctx,
        &one_cand[0],
        &one_cand[0].params,
        &two_args
    ));
    assert!(!callback_shapes_fit(
        &ctx,
        &two_cand[0],
        &two_cand[0].params,
        &zero_args
    ));
    // Void-compatible block `() -> {}` does not fit value-returning `Supplier<String>`.
    assert!(!callback_shapes_fit(
        &ctx,
        &sup_cand[0],
        &sup_cand[0].params,
        &zero_args
    ));
}

#[test]
fn callback_shapes_fit_rejects_lambda_for_non_functional_parameter() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             void takeStr(String s) {}\n\
             void caller() { takeStr(() -> {}); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (_, args) = find_call(&ctx, "takeStr");
    let cands = candidates_at_site(
        &ctx,
        &member_names_for(db.db(), a, "takeStr"),
        Site::ImplicitSelf,
    );
    assert!(!callback_shapes_fit(
        &ctx,
        &cands[0],
        &cands[0].params,
        &args
    ));
}

#[test]
fn callback_shapes_fit_handles_generic_candidate_and_exact_method_references() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.function.Consumer;\n\
         import java.util.function.Function;\n\
         class Helper {\n\
             static void acceptStr(String s) {}\n\
         }\n\
         class Host {\n\
             <T> void runGeneric(Function<T, String> fn) {}\n\
             void runStr(Consumer<String> c) {}\n\
             void runInt(Consumer<Integer> c) {}\n\
             void caller() {\n\
                 runGeneric(x -> \"ok\");\n\
                 runStr(Helper::acceptStr);\n\
                 runInt(Helper::acceptStr);\n\
             }\n\
         }\n",
    );
    let host = common::resolve_class(db.db(), "p", "Host");
    let caller_idx = common::member_index_named(db.db(), host, "caller");
    let mut ctx = common::context_for(db.db(), sf, 1, caller_idx);

    let (_, gen_args) = find_call(&ctx, "runGeneric");
    let gen_cand = candidates_at_site(
        &ctx,
        &member_names_for(db.db(), host, "runGeneric"),
        Site::ImplicitSelf,
    );
    assert!(callback_shapes_fit(
        &ctx,
        &gen_cand[0],
        &gen_cand[0].params,
        &gen_args
    ));

    let (_, str_args) = find_call(&ctx, "runStr");
    let (_, int_args) = find_call(&ctx, "runInt");
    register_method_ref_site(&mut ctx, str_args[0], None);
    register_method_ref_site(&mut ctx, int_args[0], None);

    let str_cand = candidates_at_site(
        &ctx,
        &member_names_for(db.db(), host, "runStr"),
        Site::ImplicitSelf,
    );
    let int_cand = candidates_at_site(
        &ctx,
        &member_names_for(db.db(), host, "runInt"),
        Site::ImplicitSelf,
    );
    assert!(callback_shapes_fit(
        &ctx,
        &str_cand[0],
        &str_cand[0].params,
        &str_args
    ));
    assert!(!callback_shapes_fit(
        &ctx,
        &int_cand[0],
        &int_cand[0].params,
        &int_args
    ));
}

#[test]
fn lambda_arity_fault_compact_emits_j08026_and_verbose_emits_j11003_or_j11002() {
    let lone_src = "package p;\n\
                    import java.util.function.Consumer;\n\
                    class Host {\n\
                        void run(Consumer<String> c) {}\n\
                        void caller() { run((a, b) -> {}); }\n\
                    }\n";
    // Compact mode -> LambdaParameterTypesMismatch (J08026) at the lambda range.
    let (db_c, sf_c) = java_db(lone_src);
    let host_c = common::resolve_class(db_c.db(), "p", "Host");
    let caller_c = common::member_index_named(db_c.db(), host_c, "caller");
    let mut ctx_c = common::context_for(db_c.db(), sf_c, 0, caller_c);
    let (call_c, args_c) = find_call(&ctx_c, "run");
    let cands_c = member_names_for(db_c.db(), host_c, "run");
    let tys_c = [ctx_c.error_ty()];
    let sel_c = CallSelection::of_call(&ctx_c, &cands_c, &tys_c, &args_c, true, None, &[]);
    let diag_c = diagnose_call_application(
        &mut ctx_c,
        call_c,
        "run",
        &cands_c,
        &sel_c,
        &CallArguments {
            exprs: &args_c,
            types: &tys_c,
        },
        None,
    );
    assert_eq!(diag_c.applicability, Applicability::NoneApplies);
    assert_eq!(
        diag_kinds(&ctx_c),
        vec![DiagnosticKind::LambdaParameterTypesMismatch]
    );
    assert_eq!(
        ctx_c.in_progress.diagnostics[0].range,
        ctx_c.expr_diagnostic_range(args_c[0])
    );

    // Verbose mode with lone candidate -> ArgumentTypeMismatch (J11003) at invocation range.
    let (db_v, sf_v) = java_db_verbose(lone_src);
    let host_v = common::resolve_class(db_v.db(), "p", "Host");
    let caller_v = common::member_index_named(db_v.db(), host_v, "caller");
    let mut ctx_v = common::context_for(db_v.db(), sf_v, 0, caller_v);
    let (call_v, args_v) = find_call(&ctx_v, "run");
    let cands_v = member_names_for(db_v.db(), host_v, "run");
    let tys_v = [ctx_v.error_ty()];
    let sel_v = CallSelection::of_call(&ctx_v, &cands_v, &tys_v, &args_v, true, None, &[]);
    let diag_v = diagnose_call_application(
        &mut ctx_v,
        call_v,
        "run",
        &cands_v,
        &sel_v,
        &CallArguments {
            exprs: &args_v,
            types: &tys_v,
        },
        None,
    );
    assert_eq!(diag_v.applicability, Applicability::NoneApplies);
    assert_eq!(
        diag_kinds(&ctx_v),
        vec![DiagnosticKind::ArgumentTypeMismatch]
    );
    assert_eq!(
        ctx_v.in_progress.diagnostics[0].range,
        ctx_v.invocation_range(call_v)
    );
    assert_eq!(
        ctx_v.in_progress.diagnostics[0].args[3].as_str(),
        "a lambda taking 2 parameter(s)"
    );

    // Verbose mode with another overload of different arity (`lone == false`) -> NoApplicableOverload (J11002).
    let sibling_src = "package p;\n\
                       import java.util.function.Consumer;\n\
                       class Host {\n\
                           void run(Consumer<String> c) {}\n\
                           void run(Consumer<String> c, int extra) {}\n\
                           void caller() { run((a, b) -> {}); }\n\
                       }\n";
    let (db_s, sf_s) = java_db_verbose(sibling_src);
    let host_s = common::resolve_class(db_s.db(), "p", "Host");
    let caller_s = common::member_index_named(db_s.db(), host_s, "caller");
    let mut ctx_s = common::context_for(db_s.db(), sf_s, 0, caller_s);
    let (call_s, args_s) = find_call(&ctx_s, "run");
    let cands_s = member_names_for(db_s.db(), host_s, "run");
    let tys_s = [ctx_s.error_ty()];
    let sel_s = CallSelection::of_call(&ctx_s, &cands_s, &tys_s, &args_s, true, None, &[]);
    let diag_s = diagnose_call_application(
        &mut ctx_s,
        call_s,
        "run",
        &cands_s,
        &sel_s,
        &CallArguments {
            exprs: &args_s,
            types: &tys_s,
        },
        None,
    );
    assert_eq!(diag_s.applicability, Applicability::NoneApplies);
    assert_eq!(
        diag_kinds(&ctx_s),
        vec![DiagnosticKind::NoApplicableOverload]
    );
}

#[test]
fn lambda_arity_fault_on_anonymous_class_echoes_j11015_in_compact_mode() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.function.Consumer;\n\
         class Base {\n\
             Base(Consumer<String> c) {}\n\
             void caller() { new Base((a, b) -> {}) {}; }\n\
         }\n",
    );
    let base = common::resolve_class(db.db(), "p", "Base");
    let caller_idx = common::member_index_named(db.db(), base, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (anon, args) = find_new_anon(&ctx);
    let cands = member_names_for(db.db(), base, CONSTRUCTOR_NAME);
    let base_ty = java_class_ty(db.db(), "p", "Base");
    let lists = candidates_at_site(&ctx, &cands, receiver_site(base_ty));
    let arg_tys = [ctx.error_ty()];
    let sel = CallSelection::of_candidates(&ctx, lists, &arg_tys, &args, &[]);
    let diag = diagnose_call_application(
        &mut ctx,
        anon,
        "Base",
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
            DiagnosticKind::LambdaParameterTypesMismatch,
            DiagnosticKind::AnonymousClassConstructorNotFound,
        ]
    );
}

#[test]
fn exact_method_ref_param_type_fault_emits_j08010_compact_j11003_verbose_j11002_overloaded() {
    let lone_src = "package p;\n\
                    import java.util.function.Consumer;\n\
                    class Helper {\n\
                        static void takeString(String s) {}\n\
                    }\n\
                    class Host {\n\
                        void run(Consumer<Integer> c) {}\n\
                        void caller() { run(Helper::takeString); }\n\
                    }\n";
    // Compact mode -> MethodReferenceNotApplicable (J08010) at method-ref range.
    let (db_c, sf_c) = java_db(lone_src);
    let host_c = common::resolve_class(db_c.db(), "p", "Host");
    let caller_c = common::member_index_named(db_c.db(), host_c, "caller");
    let mut ctx_c = common::context_for(db_c.db(), sf_c, 1, caller_c);
    let (call_c, args_c) = find_call(&ctx_c, "run");
    register_method_ref_site(&mut ctx_c, args_c[0], None);
    let cands_c = member_names_for(db_c.db(), host_c, "run");
    let tys_c = [ctx_c.error_ty()];
    let sel_c = CallSelection::of_call(&ctx_c, &cands_c, &tys_c, &args_c, true, None, &[]);
    let diag_c = diagnose_call_application(
        &mut ctx_c,
        call_c,
        "run",
        &cands_c,
        &sel_c,
        &CallArguments {
            exprs: &args_c,
            types: &tys_c,
        },
        None,
    );
    assert_eq!(diag_c.applicability, Applicability::NoneApplies);
    assert_eq!(
        diag_kinds(&ctx_c),
        vec![DiagnosticKind::MethodReferenceNotApplicable]
    );
    assert_eq!(
        ctx_c.in_progress.diagnostics[0].range,
        ctx_c.expr_diagnostic_range(args_c[0])
    );
    assert_eq!(
        ctx_c.in_progress.diagnostics[0].args[0].as_str(),
        "takeString"
    );

    // Verbose mode + lone candidate -> ArgumentTypeMismatch (J11003) at invocation range.
    let (db_v, sf_v) = java_db_verbose(lone_src);
    let host_v = common::resolve_class(db_v.db(), "p", "Host");
    let caller_v = common::member_index_named(db_v.db(), host_v, "caller");
    let mut ctx_v = common::context_for(db_v.db(), sf_v, 1, caller_v);
    let (call_v, args_v) = find_call(&ctx_v, "run");
    register_method_ref_site(&mut ctx_v, args_v[0], None);
    let cands_v = member_names_for(db_v.db(), host_v, "run");
    let tys_v = [ctx_v.error_ty()];
    let sel_v = CallSelection::of_call(&ctx_v, &cands_v, &tys_v, &args_v, true, None, &[]);
    let diag_v = diagnose_call_application(
        &mut ctx_v,
        call_v,
        "run",
        &cands_v,
        &sel_v,
        &CallArguments {
            exprs: &args_v,
            types: &tys_v,
        },
        None,
    );
    assert_eq!(diag_v.applicability, Applicability::NoneApplies);
    assert_eq!(
        diag_kinds(&ctx_v),
        vec![DiagnosticKind::ArgumentTypeMismatch]
    );
    assert_eq!(
        ctx_v.in_progress.diagnostics[0].range,
        ctx_v.invocation_range(call_v)
    );
    assert_eq!(
        ctx_v.in_progress.diagnostics[0].args[3].as_str(),
        "'::takeString'"
    );

    // Verbose mode + sibling different-arity overload -> NoApplicableOverload (J11002).
    let sibling_src = "package p;\n\
                       import java.util.function.Consumer;\n\
                       class Helper {\n\
                           static void takeString(String s) {}\n\
                       }\n\
                       class Host {\n\
                           void run(Consumer<Integer> c) {}\n\
                           void run(Consumer<Integer> c, int extra) {}\n\
                           void caller() { run(Helper::takeString); }\n\
                       }\n";
    let (db_s, sf_s) = java_db_verbose(sibling_src);
    let host_s = common::resolve_class(db_s.db(), "p", "Host");
    let caller_s = common::member_index_named(db_s.db(), host_s, "caller");
    let mut ctx_s = common::context_for(db_s.db(), sf_s, 1, caller_s);
    let (call_s, args_s) = find_call(&ctx_s, "run");
    register_method_ref_site(&mut ctx_s, args_s[0], None);
    let cands_s = member_names_for(db_s.db(), host_s, "run");
    let tys_s = [ctx_s.error_ty()];
    let sel_s = CallSelection::of_call(&ctx_s, &cands_s, &tys_s, &args_s, true, None, &[]);
    let diag_s = diagnose_call_application(
        &mut ctx_s,
        call_s,
        "run",
        &cands_s,
        &sel_s,
        &CallArguments {
            exprs: &args_s,
            types: &tys_s,
        },
        None,
    );
    assert_eq!(diag_s.applicability, Applicability::NoneApplies);
    assert_eq!(
        diag_kinds(&ctx_s),
        vec![DiagnosticKind::NoApplicableOverload]
    );
}

#[test]
fn exact_method_ref_fault_on_creation_uses_creation_head_range_in_verbose_and_echoes_for_anon() {
    let new_src = "package p;\n\
                   import java.util.function.Consumer;\n\
                   class Helper {\n\
                       static void takeString(String s) {}\n\
                   }\n\
                   class Box {\n\
                       Box(Consumer<Integer> c) {}\n\
                       void caller() { new Box(Helper::takeString); }\n\
                   }\n";
    let (db_v, sf_v) = java_db_verbose(new_src);
    let box_tid = common::resolve_class(db_v.db(), "p", "Box");
    let caller_v = common::member_index_named(db_v.db(), box_tid, "caller");
    let mut ctx_v = common::context_for(db_v.db(), sf_v, 1, caller_v);
    let (new_expr, args_v) = find_new(&ctx_v);
    register_method_ref_site(&mut ctx_v, args_v[0], None);
    let cands_v = member_names_for(db_v.db(), box_tid, CONSTRUCTOR_NAME);
    let box_ty = java_class_ty(db_v.db(), "p", "Box");
    let lists_v = candidates_at_site(&ctx_v, &cands_v, receiver_site(box_ty));
    let tys_v = [ctx_v.error_ty()];
    let sel_v = CallSelection::of_candidates(&ctx_v, lists_v, &tys_v, &args_v, &[]);
    let _ = diagnose_call_application(
        &mut ctx_v,
        new_expr,
        "Box",
        &cands_v,
        &sel_v,
        &CallArguments {
            exprs: &args_v,
            types: &tys_v,
        },
        None,
    );
    assert_eq!(
        diag_kinds(&ctx_v),
        vec![DiagnosticKind::ArgumentTypeMismatch]
    );
    assert_eq!(
        ctx_v.in_progress.diagnostics[0].range,
        ctx_v.creation_head_range(new_expr)
    );

    let anon_src = "package p;\n\
                    import java.util.function.Consumer;\n\
                    class Helper {\n\
                        static void takeString(String s) {}\n\
                    }\n\
                    class Box {\n\
                        Box(Consumer<Integer> c) {}\n\
                        void caller() { new Box(Helper::takeString) {}; }\n\
                    }\n";
    let (db_a, sf_a) = java_db(anon_src);
    let box_a = common::resolve_class(db_a.db(), "p", "Box");
    let caller_a = common::member_index_named(db_a.db(), box_a, "caller");
    let mut ctx_a = common::context_for(db_a.db(), sf_a, 1, caller_a);
    let (anon_expr, args_a) = find_new_anon(&ctx_a);
    register_method_ref_site(&mut ctx_a, args_a[0], None);
    let cands_a = member_names_for(db_a.db(), box_a, CONSTRUCTOR_NAME);
    let box_ty_a = java_class_ty(db_a.db(), "p", "Box");
    let lists_a = candidates_at_site(&ctx_a, &cands_a, receiver_site(box_ty_a));
    let tys_a = [ctx_a.error_ty()];
    let sel_a = CallSelection::of_candidates(&ctx_a, lists_a, &tys_a, &args_a, &[]);
    let _ = diagnose_call_application(
        &mut ctx_a,
        anon_expr,
        "Box",
        &cands_a,
        &sel_a,
        &CallArguments {
            exprs: &args_a,
            types: &tys_a,
        },
        None,
    );
    assert_eq!(
        diag_kinds(&ctx_a),
        vec![
            DiagnosticKind::MethodReferenceNotApplicable,
            DiagnosticKind::AnonymousClassConstructorNotFound,
        ]
    );
}
