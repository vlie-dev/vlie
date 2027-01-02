// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated unit tests for `vlie_inference_candidate_preparation::function_value_candidate`.

use std::sync::Arc;

use rustc_hash::FxHashMap;
use vlie_hir_queries::{
    BindingId, Facts, FunctionLoc, InnerClass, ValueAliases, function_body, inner_class_bodies,
};
use vlie_inference_candidate_preparation::function_value_candidate::CandidateFunctionValueOps as _;
use vlie_inference_context::context::{InferenceContext, LivePclaFrame};
use vlie_inference_context::state::{Candidate, TypeArgFit};
use vlie_name_resolution::ResolvedName;
use vlie_name_resolution::import_map::file_import_map;
use vlie_salsa::{Db, SourceFile, TestDb};
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, array_ty, context_for, fn_ty,
    member_index_named, prim_ty, resolve_class,
};

fn binding_named<'db>(ctx: &InferenceContext<'db>, name: &str) -> BindingId<'db> {
    ctx.bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, b)| (b.name.as_str() == name).then_some(id))
        .unwrap_or_else(|| panic!("expected binding `{name}`"))
}

fn context_for_loc<'db>(
    db: &'db dyn Db,
    sf: SourceFile,
    func: FunctionLoc<'db>,
) -> InferenceContext<'db> {
    let bwsm = function_body(db, func);
    let fim = file_import_map(db, sf);
    InferenceContext::new(db, func, bwsm, fim)
}

// ── Non-function types return None ─────────────────────────────────────────

#[test]
fn function_value_returns_none_for_all_non_function_type_kinds() {
    let (mut db, sf) = TestDb::single_kotlin("class Box<T> { fun m() {} }\n");
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 0, 0);

    let box_id = resolve_class(ctx.db, "", "Box");
    let int_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let box_int = applied_ty(
        ctx.db,
        box_id,
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );
    let name = ResolvedName::Error;

    let non_functions = [
        int_ty,
        box_int,
        prim_ty(ctx.db, PrimitiveType::Int),
        array_ty(ctx.db, int_ty),
        Type::new_error(ctx.db),
        Type::new(ctx.db, TypeKind::Never, Nullability::NotNull),
        Type::new(
            ctx.db,
            TypeKind::TypeParam {
                owner: box_id,
                index: 0,
            },
            Nullability::NotNull,
        ),
        Type::new(
            ctx.db,
            TypeKind::Flexible {
                lower: int_ty,
                upper: int_ty.with_top_nullability(ctx.db, Nullability::Nullable),
            },
            Nullability::Unknown,
        ),
        Type::new(
            ctx.db,
            TypeKind::Intersection(Box::new([int_ty, box_int])),
            Nullability::NotNull,
        ),
    ];

    for ty in non_functions {
        assert!(Candidate::function_value(&ctx, &name, ty).is_none());
    }
}

// ── Plain, receiver, suspend, nullable, and higher-order function types ────

#[test]
fn function_value_builds_zero_arg_candidate_with_expected_default_metadata() {
    let (mut db, sf) = TestDb::single_kotlin("fun host(f: () -> Unit) {}\n");
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 0, 0);

    let unit_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Unit"),
        &[],
        Nullability::NotNull,
    );
    let binding = binding_named(&ctx, "f");
    let name = ResolvedName::Local(binding);
    let ty = fn_ty(ctx.db, None, &[], unit_ty, false);

    let cand = Candidate::function_value(&ctx, &name, ty).expect("zero-arg candidate");
    assert_eq!(cand.name, name);
    assert_eq!(cand.method_name.as_str(), "invoke");
    assert!(cand.type_params.is_none());
    assert!(!cand.varargs);
    assert!(cand.params.is_empty());
    assert!(cand.kotlin_mapping.is_none());
    assert_eq!(cand.result.probe(), unit_ty);
    assert!(cand.result.implicit_return.is_none());
    assert!(!cand.polymorphic_signature);
    assert!(cand.throws.is_empty());
    assert!(cand.thrown.is_empty());
    assert!(cand.accessible);
    assert!(!cand.is_abstract);
    assert!(cand.cls_subst.is_none());
    assert_eq!(cand.type_arg_fit, TypeArgFit::Fits);
    assert!(cand.called_on.is_none());
    assert!(cand.dispatch.is_none());
    assert!(cand.extended.is_none());
}

#[test]
fn function_value_preserves_parameter_order_and_prepends_extension_receiver() {
    let (mut db, sf) = TestDb::single_kotlin("class Recv\nfun host() {}\n");
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 1, 0);

    let recv_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "", "Recv"),
        &[],
        Nullability::NotNull,
    );
    let int_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let bool_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Boolean"),
        &[],
        Nullability::NotNull,
    );

    let plain = fn_ty(ctx.db, None, &[int_ty, str_ty], bool_ty, false);
    let plain_cand =
        Candidate::function_value(&ctx, &ResolvedName::Error, plain).expect("plain fn");
    assert_eq!(plain_cand.params, vec![int_ty, str_ty]);
    assert_eq!(plain_cand.result.probe(), bool_ty);
    assert!(plain_cand.extended.is_none());

    let ext_only = fn_ty(ctx.db, Some(recv_ty), &[], int_ty, false);
    let ext_only_cand =
        Candidate::function_value(&ctx, &ResolvedName::Error, ext_only).expect("ext zero-arg fn");
    assert_eq!(ext_only_cand.params, vec![recv_ty]);
    assert_eq!(ext_only_cand.result.probe(), int_ty);
    assert!(ext_only_cand.extended.is_none());

    let ext_args = fn_ty(ctx.db, Some(recv_ty), &[int_ty, str_ty], bool_ty, false);
    let ext_args_cand =
        Candidate::function_value(&ctx, &ResolvedName::Error, ext_args).expect("ext multi-arg fn");
    assert_eq!(ext_args_cand.params, vec![recv_ty, int_ty, str_ty]);
    assert_eq!(ext_args_cand.result.probe(), bool_ty);
}

#[test]
fn function_value_handles_suspend_nullable_and_higher_order_function_types() {
    let (mut db, sf) = TestDb::single_kotlin("fun host() {}\n");
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 0, 0);

    let int_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let bool_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Boolean"),
        &[],
        Nullability::NotNull,
    );

    let susp = fn_ty(ctx.db, None, &[int_ty], str_ty, true);
    let susp_cand = Candidate::function_value(&ctx, &ResolvedName::Error, susp).expect("suspend");
    assert_eq!(susp_cand.params, vec![int_ty]);
    assert_eq!(susp_cand.result.probe(), str_ty);

    let nullable_fn = Type::new(
        ctx.db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([str_ty]),
            ret: bool_ty,
            suspend: false,
        },
        Nullability::Nullable,
    );
    let null_cand =
        Candidate::function_value(&ctx, &ResolvedName::Error, nullable_fn).expect("nullable fn");
    assert_eq!(null_cand.params, vec![str_ty]);
    assert_eq!(null_cand.result.probe(), bool_ty);

    let inner_fn = fn_ty(ctx.db, None, &[str_ty], bool_ty, false);
    let higher = fn_ty(ctx.db, None, &[int_ty], inner_fn, false);
    let ho_cand =
        Candidate::function_value(&ctx, &ResolvedName::Error, higher).expect("higher order");
    assert_eq!(ho_cand.params, vec![int_ty]);
    assert_eq!(ho_cand.result.probe(), inner_fn);
}

// ── Vararg parameter unwrapping via kt_candidate_params ────────────────────

#[test]
fn function_value_unwraps_trailing_vararg_on_local_function_and_sets_varargs_true() {
    let (mut db, sf) = TestDb::single_kotlin(
        "fun outer() {\n\
             fun gather(prefix: Int, vararg items: String): Boolean = true\n\
         }\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 0);

    let int_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let bool_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Boolean"),
        &[],
        Nullability::NotNull,
    );
    let arr_str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Array"),
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );

    let binding = binding_named(&ctx, "gather");
    let ty = fn_ty(ctx.db, None, &[int_ty, arr_str_ty], bool_ty, false);
    ctx.binding_types.insert(binding, InferTy::Resolved(ty));

    let cand =
        Candidate::function_value(&ctx, &ResolvedName::Local(binding), ty).expect("local vararg");
    assert!(cand.varargs);
    assert_eq!(cand.params, vec![int_ty, str_ty]);
    assert_eq!(cand.result.probe(), bool_ty);
}

#[test]
fn function_value_unwraps_non_trailing_vararg_without_marking_varargs_true() {
    let (mut db, sf) = TestDb::single_kotlin(
        "fun outer() {\n\
             fun middle(vararg items: String, tail: Int): Int = tail\n\
         }\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 0);

    let int_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let arr_str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Array"),
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );

    let binding = binding_named(&ctx, "middle");
    let ty = fn_ty(ctx.db, None, &[arr_str_ty, int_ty], int_ty, false);
    ctx.binding_types.insert(binding, InferTy::Resolved(ty));

    let cand = Candidate::function_value(&ctx, &ResolvedName::Local(binding), ty)
        .expect("non-trailing vararg");
    assert!(!cand.varargs);
    assert_eq!(cand.params, vec![str_ty, int_ty]);
}

#[test]
fn function_value_shifts_vararg_index_past_extension_receiver() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Target\n\
         fun outer() {\n\
             fun Target.collect(vararg items: String): Int = 0\n\
         }\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);

    let target_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "", "Target"),
        &[],
        Nullability::NotNull,
    );
    let int_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let arr_str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Array"),
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );

    let binding = binding_named(&ctx, "collect");
    let ty = fn_ty(ctx.db, Some(target_ty), &[arr_str_ty], int_ty, false);
    ctx.binding_types.insert(binding, InferTy::Resolved(ty));

    let cand =
        Candidate::function_value(&ctx, &ResolvedName::Local(binding), ty).expect("ext vararg");
    assert!(cand.varargs);
    assert_eq!(cand.params, vec![target_ty, str_ty]);
}

#[test]
fn function_value_unwraps_vararg_for_top_level_member_and_primitive_array() {
    let (mut db, sf) = TestDb::single_kotlin(
        "package demo\n\
         fun topVararg(vararg nums: Int): Int = 0\n\
         class Holder {\n\
             fun memberVararg(head: String, vararg rest: Int): String = head\n\
         }\n",
    );
    db.add_kotlin("package kotlin\nclass IntArray : Any()\n");
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();

    let holder_id = resolve_class(db.db(), "demo", "Holder");
    let member_idx = member_index_named(db.db(), holder_id, "memberVararg");
    let ctx = context_for(db.db(), sf, 1, member_idx);

    let int_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let int_array_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "IntArray"),
        &[],
        Nullability::NotNull,
    );

    // Top-level function with primitive IntArray vararg parameter.
    let top_name = ResolvedName::TopLevelFn {
        file: sf.file_id(ctx.db),
        item_index: 0,
    };
    let top_fn_ty = fn_ty(ctx.db, None, &[int_array_ty], int_ty, false);
    let top_cand = Candidate::function_value(&ctx, &top_name, top_fn_ty).expect("top-level vararg");
    assert!(top_cand.varargs);
    assert_eq!(top_cand.params, vec![int_ty]);

    // Member function with raw TypeKind::Array vararg parameter.
    let mem_name = ResolvedName::Member {
        owner: holder_id,
        member_index: member_idx,
    };
    let raw_arr_ty = array_ty(ctx.db, int_ty);
    let mem_fn_ty = fn_ty(ctx.db, None, &[str_ty, raw_arr_ty], str_ty, false);
    let mem_cand = Candidate::function_value(&ctx, &mem_name, mem_fn_ty).expect("member vararg");
    assert!(mem_cand.varargs);
    assert_eq!(mem_cand.params, vec![str_ty, int_ty]);

    // Non-array type at vararg slot falls back to keeping the param untouched.
    let non_arr_fn_ty = fn_ty(ctx.db, None, &[str_ty, str_ty], str_ty, false);
    let fallback_cand =
        Candidate::function_value(&ctx, &mem_name, non_arr_fn_ty).expect("non-array fallback");
    assert!(fallback_cand.varargs);
    assert_eq!(fallback_cand.params, vec![str_ty, str_ty]);

    // Fewer function-type params than vararg index does not panic and clears varargs.
    let short_fn_ty = fn_ty(ctx.db, None, &[str_ty], str_ty, false);
    let short_cand =
        Candidate::function_value(&ctx, &mem_name, short_fn_ty).expect("short param list");
    assert!(!short_cand.varargs);
    assert_eq!(short_cand.params, vec![str_ty]);
}

#[test]
fn function_value_unwraps_vararg_on_captured_local_function() {
    let (mut db, sf) = TestDb::single_kotlin(
        "interface Runner { fun run() }\n\
         fun outer(): Runner {\n\
             fun helper(vararg tags: String): Int = 0\n\
             return object : Runner {\n\
                 override fun run() { helper() }\n\
             }\n\
         }\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();

    let outer_ctx = context_for(db.db(), sf, 1, 0);
    let helper_binding = binding_named(&outer_ctx, "helper");

    let run_loc = inner_class_bodies(db.db(), outer_ctx.func, InnerClass::Anonymous(0))
        .into_iter()
        .next()
        .expect("Runner.run body");
    let mut inner_ctx = context_for_loc(db.db(), sf, run_loc);

    let int_ty = applied_ty(
        inner_ctx.db,
        resolve_class(inner_ctx.db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        inner_ctx.db,
        resolve_class(inner_ctx.db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let arr_str_ty = applied_ty(
        inner_ctx.db,
        resolve_class(inner_ctx.db, "kotlin", "Array"),
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let helper_ty = fn_ty(inner_ctx.db, None, &[arr_str_ty], int_ty, false);

    let mut bindings = FxHashMap::default();
    bindings.insert(helper_binding, helper_ty);
    inner_ctx.live_pcla_ancestors.insert(
        outer_ctx.func,
        Arc::new(LivePclaFrame {
            bindings,
            receivers: FxHashMap::default(),
            class: InnerClass::Anonymous(0),
            facts: Facts::default(),
            aliases: ValueAliases::default(),
            implicit_params: None,
        }),
    );

    let captured = ResolvedName::Captured {
        owner: outer_ctx.func,
        binding: helper_binding,
    };
    let cand =
        Candidate::function_value(&inner_ctx, &captured, helper_ty).expect("captured vararg");
    assert!(cand.varargs);
    assert_eq!(cand.params, vec![str_ty]);
    assert_eq!(cand.result.probe(), int_ty);
}

#[test]
fn function_value_ignores_java_method_varargs_since_kt_candidate_params_is_none() {
    let (mut db, sf) = TestDb::single_java(
        "class JavaUtil {\n\
             void log(String... args) {}\n\
         }\n",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 0, 0);

    let util_id = resolve_class(ctx.db, "", "JavaUtil");
    let log_idx = member_index_named(ctx.db, util_id, "log");
    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "java.lang", "String"),
        &[],
        Nullability::Unknown,
    );
    let arr_ty = array_ty(ctx.db, str_ty);
    let unit_ty = Type::new(ctx.db, TypeKind::Unit, Nullability::NotNull);
    let ty = fn_ty(ctx.db, None, &[arr_ty], unit_ty, false);

    let cand = Candidate::function_value(
        &ctx,
        &ResolvedName::Member {
            owner: util_id,
            member_index: log_idx,
        },
        ty,
    )
    .expect("function value in java ctx");
    assert!(!cand.varargs);
    assert_eq!(cand.params, vec![arr_ty]);
}
