// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated unit tests for `vlie_inference_candidate_mapping::bare_candidate_mapping`.

mod scope_and_shape;

use smallvec::smallvec;
use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_candidate_mapping::bare_candidate_mapping::{
    candidates_for_bare, function_value_forms, functions_first,
};
use vlie_inference_context::context::{InferenceContext, LambdaReceiver};
use vlie_inference_overload_applicability::receiver_reachability::Reached;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TestDb;
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use crate::common::{
    add_kotlin_stdlib_stubs, applied_ty, context_for, find_expr, fn_ty, resolve_class,
};

pub(super) fn call_expr<'db>(ctx: &InferenceContext<'db>, name: &str) -> ExprId<'db> {
    find_expr(
        ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == name),
    )
}

pub(super) fn binding_named<'db>(
    ctx: &InferenceContext<'db>,
    name: &str,
) -> vlie_hir_queries::BindingId<'db> {
    ctx.bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, b)| (b.name.as_str() == name).then_some(id))
        .unwrap_or_else(|| panic!("expected binding `{name}`"))
}

#[test]
fn function_value_forms_returns_empty_for_non_function_type() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         fun caller(x: Int) {\n\
             x()\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 0, 0);
    let call = call_expr(&ctx, "x");
    let bx = binding_named(&ctx, "x");
    let int_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );

    let forms = function_value_forms(&ctx, call, &ResolvedName::Local(bx), int_ty);
    assert!(forms.is_empty());
}

#[test]
fn function_value_forms_returns_single_written_form_for_plain_function_type() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         fun caller(f: (Int) -> String) {\n\
             f(1)\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 0, 0);
    let call = call_expr(&ctx, "f");
    let bf = binding_named(&ctx, "f");
    let int_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let f_ty = fn_ty(db.db(), None, &[int_ty], str_ty, false);

    let forms = function_value_forms(&ctx, call, &ResolvedName::Local(bf), f_ty);
    assert_eq!(forms.len(), 1);
    assert_eq!(forms[0].params, vec![int_ty]);
    assert_eq!(forms[0].result.probe(), str_ty);
    assert!(forms[0].extended.is_none());
    assert!(forms[0].called_on.is_none());
}

#[test]
fn function_value_forms_for_extension_function_type_with_and_without_matching_implicit_receiver() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         open class Scope\n\
         class SubScope : Scope()\n\
         class Unrelated {\n\
             fun withoutMatch(f: Scope.(Int) -> String) {\n\
                 f(Scope(), 1)\n\
             }\n\
         }\n\
         class SubHost : SubScope() {\n\
             fun withMatch(f: Scope.(Int) -> String) {\n\
                 f(1)\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    let scope_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "Scope"),
        &[],
        Nullability::NotNull,
    );
    let sub_host_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "SubHost"),
        &[],
        Nullability::NotNull,
    );
    let int_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let ext_fn_ty = fn_ty(db.db(), Some(scope_ty), &[int_ty], str_ty, false);

    // Inside `Unrelated`: no implicit receiver fits `Scope` -> only written form `[Scope, Int]`.
    let ctx_no = context_for(db.db(), sf, 2, 0);
    let call_no = call_expr(&ctx_no, "f");
    let bf_no = binding_named(&ctx_no, "f");
    let forms_no = function_value_forms(&ctx_no, call_no, &ResolvedName::Local(bf_no), ext_fn_ty);
    assert_eq!(forms_no.len(), 1);
    assert_eq!(forms_no[0].params, vec![scope_ty, int_ty]);
    assert!(forms_no[0].extended.is_none());
    assert!(forms_no[0].called_on.is_none());

    // Inside `SubHost : SubScope : Scope`: implicit receiver fits `Scope` -> `[implicit, written]`.
    let ctx_yes = context_for(db.db(), sf, 3, 0);
    let call_yes = call_expr(&ctx_yes, "f");
    let bf_yes = binding_named(&ctx_yes, "f");
    let forms_yes =
        function_value_forms(&ctx_yes, call_yes, &ResolvedName::Local(bf_yes), ext_fn_ty);
    assert_eq!(forms_yes.len(), 2);

    // First form takes `SubHost` implicitly and drops the receiver parameter.
    assert_eq!(forms_yes[0].params, vec![int_ty]);
    assert_eq!(forms_yes[0].extended, Some(scope_ty));
    assert_eq!(forms_yes[0].called_on, Some(sub_host_ty));
    // Second form takes `Scope` as its first written argument.
    assert_eq!(forms_yes[1].params, vec![scope_ty, int_ty]);
    assert!(forms_yes[1].extended.is_none());
    assert!(forms_yes[1].called_on.is_none());
}

#[test]
fn function_value_forms_unwraps_flexible_callable_type_and_matches_lambda_receiver() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         class Ctx\n\
         fun runWith(block: Ctx.() -> Unit) {}\n\
         fun caller(f: Ctx.(Int) -> String) {\n\
             runWith {\n\
                 f(1)\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    let mut ctx = context_for(db.db(), sf, 2, 0);
    let call = call_expr(&ctx, "f");
    let bf = binding_named(&ctx, "f");
    let ctx_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "Ctx"),
        &[],
        Nullability::NotNull,
    );
    let int_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let lambda_expr = find_expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let lambda_scope = ctx
        .bwsm
        .scopes
        .expr_scopes
        .get(&call)
        .and_then(|&s| ctx.bwsm.scopes.lambda_scopes(s).next())
        .expect("expected lambda scope");
    ctx.lambda_receiver_scopes.insert(
        lambda_scope,
        LambdaReceiver {
            lambda: lambda_expr,
            ty: ctx_ty,
        },
    );

    let lower_fn = fn_ty(db.db(), Some(ctx_ty), &[int_ty], str_ty, false);
    let flex_fn = Type::new(
        db.db(),
        TypeKind::Flexible {
            lower: lower_fn,
            upper: lower_fn.with_top_nullability(db.db(), Nullability::Nullable),
        },
        Nullability::Unknown,
    );

    let forms = function_value_forms(&ctx, call, &ResolvedName::Local(bf), flex_fn);
    assert_eq!(forms.len(), 2);
    assert_eq!(forms[0].params, vec![int_ty]);
    assert_eq!(forms[0].called_on, Some(ctx_ty));
    assert_eq!(forms[1].params, vec![ctx_ty, int_ty]);
}

#[test]
fn candidates_for_bare_handles_declared_function_plain_value_and_extension_value() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, file_id) = db.add_kotlin(
        "package demo\n\
         class Scope {\n\
             fun caller(plain: (Int) -> String, ext: Scope.(Int) -> String) {\n\
                 helper(1)\n\
                 plain(1)\n\
                 ext(1)\n\
             }\n\
         }\n\
         fun helper(x: Int): String = \"\"\n",
    );
    db.seal_workspace();

    let mut ctx = context_for(db.db(), sf, 0, 0);
    let scope_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "Scope"),
        &[],
        Nullability::NotNull,
    );
    let int_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let b_plain = binding_named(&ctx, "plain");
    let b_ext = binding_named(&ctx, "ext");
    ctx.binding_types.insert(
        b_plain,
        InferTy::Resolved(fn_ty(db.db(), None, &[int_ty], str_ty, false)),
    );
    ctx.binding_types.insert(
        b_ext,
        InferTy::Resolved(fn_ty(db.db(), Some(scope_ty), &[int_ty], str_ty, false)),
    );

    // 1. Declared top-level function -> single candidate (value_callee_type is None).
    let helper_call = call_expr(&ctx, "helper");
    let helper_reached = Reached::declared(ResolvedName::TopLevelFn {
        file: file_id,
        item_index: 1,
    });
    let helper_cands = candidates_for_bare(&ctx, helper_call, &helper_reached);
    assert_eq!(helper_cands.len(), 1);
    assert_eq!(helper_cands[0].method_name.as_str(), "helper");

    // 2. Non-extension function value -> single candidate.
    let plain_call = call_expr(&ctx, "plain");
    let plain_cands = candidates_for_bare(
        &ctx,
        plain_call,
        &Reached::declared(ResolvedName::Local(b_plain)),
    );
    assert_eq!(plain_cands.len(), 1);
    assert_eq!(plain_cands[0].params, vec![int_ty]);

    // 3. Extension function value inside `Scope` -> two forms (implicit receiver + written receiver).
    let ext_call = call_expr(&ctx, "ext");
    let ext_cands = candidates_for_bare(
        &ctx,
        ext_call,
        &Reached::declared(ResolvedName::Local(b_ext)),
    );
    assert_eq!(ext_cands.len(), 2);
    assert_eq!(ext_cands[0].params, vec![int_ty]);
    assert_eq!(ext_cands[0].called_on, Some(scope_ty));
    assert_eq!(ext_cands[1].params, vec![scope_ty, int_ty]);
}

#[test]
fn candidates_for_bare_pops_written_form_for_local_extension_function_declaration() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         class Scope {\n\
             fun withReceiver() {\n\
                 fun Scope.localExt(x: Int): String = \"\"\n\
                 localExt(1)\n\
             }\n\
         }\n\
         class Other {\n\
             fun withoutReceiver() {\n\
                 fun Scope.localExt(x: Int): String = \"\"\n\
                 localExt(1)\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    let scope_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "Scope"),
        &[],
        Nullability::NotNull,
    );
    let int_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let local_ext_ty = fn_ty(db.db(), Some(scope_ty), &[int_ty], str_ty, false);

    // Inside `Scope`: implicit form stays, written form popped -> 1 candidate.
    let mut ctx_with = context_for(db.db(), sf, 0, 0);
    let call_with = call_expr(&ctx_with, "localExt");
    let b_with = binding_named(&ctx_with, "localExt");
    ctx_with
        .binding_types
        .insert(b_with, InferTy::Resolved(local_ext_ty));
    let cands_with = candidates_for_bare(
        &ctx_with,
        call_with,
        &Reached::declared(ResolvedName::Local(b_with)),
    );
    assert_eq!(cands_with.len(), 1);
    assert_eq!(cands_with[0].params, vec![int_ty]);
    assert_eq!(cands_with[0].called_on, Some(scope_ty));

    // Inside `Other`: no implicit `Scope` receiver, written form popped -> 0 candidates.
    let mut ctx_without = context_for(db.db(), sf, 1, 0);
    let call_without = call_expr(&ctx_without, "localExt");
    let b_without = binding_named(&ctx_without, "localExt");
    ctx_without
        .binding_types
        .insert(b_without, InferTy::Resolved(local_ext_ty));
    let cands_without = candidates_for_bare(
        &ctx_without,
        call_without,
        &Reached::declared(ResolvedName::Local(b_without)),
    );
    assert!(cands_without.is_empty());
}

#[test]
fn functions_first_prefers_functions_and_local_fn_decls_over_values_when_multiple_exist() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         class Host {\n\
             val item: () -> Unit = {}\n\
             fun item() {}\n\
             fun caller(valFn: () -> Unit) {\n\
                 fun localFn() {}\n\
                 item()\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    let mut ctx = context_for(db.db(), sf, 0, 2);
    let call = call_expr(&ctx, "item");
    let host_tid = resolve_class(db.db(), "demo", "Host");
    let unit_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Unit"),
        &[],
        Nullability::NotNull,
    );
    let fn_unit = fn_ty(db.db(), None, &[], unit_ty, false);
    let b_val = binding_named(&ctx, "valFn");
    let b_local = binding_named(&ctx, "localFn");
    ctx.binding_types.insert(b_val, InferTy::Resolved(fn_unit));
    ctx.binding_types
        .insert(b_local, InferTy::Resolved(fn_unit));

    let indices = crate::common::member_indices_named(db.db(), host_tid, "item");
    let prop_reached = Reached::declared(ResolvedName::Member {
        owner: host_tid,
        member_index: indices[0],
    });
    let fn_reached = Reached::declared(ResolvedName::Member {
        owner: host_tid,
        member_index: indices[1],
    });
    let val_reached = Reached::declared(ResolvedName::Local(b_val));
    let local_fn_reached = Reached::declared(ResolvedName::Local(b_local));

    // Singleton value is untouched.
    let single = functions_first(&ctx, call, smallvec![val_reached.clone()]);
    assert_eq!(single.as_slice(), std::slice::from_ref(&val_reached));

    // All values (no function) -> keeps all values.
    let all_vals = functions_first(
        &ctx,
        call,
        smallvec![val_reached.clone(), prop_reached.clone()],
    );
    assert_eq!(all_vals.len(), 2);

    // Mixed member function + member property -> retains only the function.
    let mixed = functions_first(
        &ctx,
        call,
        smallvec![prop_reached.clone(), fn_reached.clone()],
    );
    assert_eq!(mixed.as_slice(), &[fn_reached]);

    // Mixed local function declaration + local function value -> retains only the local function declaration.
    let local_mixed = functions_first(&ctx, call, smallvec![val_reached, local_fn_reached.clone()]);
    assert_eq!(local_mixed.as_slice(), &[local_fn_reached]);
}
