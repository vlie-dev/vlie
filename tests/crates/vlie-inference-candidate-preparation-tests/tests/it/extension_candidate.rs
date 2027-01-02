// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated unit tests for `vlie_inference_candidate_preparation::extension_candidate`.

use std::sync::Arc;

use rustc_hash::FxHashMap;
use vlie_core::Language;
use vlie_hir_queries::{
    BindingId, Expr, Facts, FunctionLoc, InnerClass, ValueAliases, function_body,
    inner_class_bodies,
};
use vlie_inference_candidate_preparation::extension_candidate::{candidate, declared_candidate};
use vlie_inference_context::context::{InferenceContext, LivePclaFrame};
use vlie_inference_context::state::{Receiver, Site};
use vlie_inference_overload_applicability::receiver_reachability::Reached;
use vlie_name_resolution::ResolvedName;
use vlie_name_resolution::import_map::file_import_map;
use vlie_salsa::{Db, SourceFile, TestDb};
use vlie_type_model::{InferTy, Nullability, TypeArg, TypeKind};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, context_for, find_expr, fn_ty,
    member_index_named, resolve_class,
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

// ── declared_candidate ─────────────────────────────────────────────────────

#[test]
fn declared_candidate_strips_receiver_from_kotlin_file_facade_extension_and_keeps_top_level_fn() {
    let mut db = TestDb::new();
    let (ext_sf, ext_fid) = db.add_file_at(
        "src/demo/Helpers.kt",
        "package demo\n\
         class Target\n\
         fun Target.zero(): Int = 1\n\
         fun Target.two(a: Int, b: String): Boolean = true\n",
        Language::Kotlin,
    );
    let (use_sf, _) = db.add_kotlin("package demo\nfun caller() {}\n");
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();

    let ctx = context_for(db.db(), use_sf, 0, 0);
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

    // TopLevelFn returns its declared value parameters without receiver.
    let top_zero = ResolvedName::TopLevelFn {
        file: ext_fid,
        item_index: 1,
    };
    let top_zero_cand = declared_candidate(&ctx, &top_zero, Site::Declared).expect("top zero");
    assert!(top_zero_cand.params.is_empty());
    assert_eq!(top_zero_cand.result.probe(), int_ty);

    let top_two = ResolvedName::TopLevelFn {
        file: ext_fid,
        item_index: 2,
    };
    let top_two_cand = declared_candidate(&ctx, &top_two, Site::Declared).expect("top two");
    assert_eq!(top_two_cand.params, vec![int_ty, str_ty]);
    assert_eq!(top_two_cand.result.probe(), bool_ty);

    // File facade lists the receiver first; `declared_candidate` removes it.
    let facade_id = resolve_class(ctx.db, "demo", "HelpersKt");
    assert!(ctx.type_decl(facade_id).is_kotlin_file_facade(ctx.db));
    let zero_idx = member_index_named(ctx.db, facade_id, "zero");
    let two_idx = member_index_named(ctx.db, facade_id, "two");

    let facade_zero = declared_candidate(
        &ctx,
        &ResolvedName::Member {
            owner: facade_id,
            member_index: zero_idx,
        },
        Site::Declared,
    )
    .expect("facade zero");
    assert!(facade_zero.params.is_empty());
    assert_eq!(facade_zero.result.probe(), int_ty);

    let facade_two = declared_candidate(
        &ctx,
        &ResolvedName::Extension {
            receiver: facade_id,
            member_index: two_idx,
        },
        Site::Declared,
    )
    .expect("facade two");
    assert_eq!(facade_two.params, vec![int_ty, str_ty]);
    assert_eq!(facade_two.result.probe(), bool_ty);

    assert!(ext_sf != use_sf);
}

#[test]
fn declared_candidate_substitutes_generic_dispatch_site_on_member_extension_and_subclass() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Target\n\
         open class Host<T> {\n\
             fun Target.emit(item: T): T = item\n\
             fun plain(x: T, y: Int): T = x\n\
         }\n\
         class StringHost : Host<String>()\n\
         fun caller() {}\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 3, 0);

    let host_id = resolve_class(ctx.db, "", "Host");
    let str_host_id = resolve_class(ctx.db, "", "StringHost");
    let emit_idx = member_index_named(ctx.db, host_id, "emit");
    let plain_idx = member_index_named(ctx.db, host_id, "plain");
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

    let emit_name = ResolvedName::Member {
        owner: host_id,
        member_index: emit_idx,
    };

    // Site::Declared keeps Host's type parameter `T` unsubstituted.
    let declared = declared_candidate(&ctx, &emit_name, Site::Declared).expect("declared emit");
    assert_eq!(declared.params.len(), 1);
    assert!(matches!(
        declared.params[0].kind(ctx.db),
        TypeKind::TypeParam { owner, index: 0 } if *owner == host_id
    ));
    assert_eq!(declared.result.probe(), declared.params[0]);

    // Site::Receiver(Host<Int>) substitutes T -> Int.
    let host_int = applied_ty(
        ctx.db,
        host_id,
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );
    let dispatched = declared_candidate(
        &ctx,
        &emit_name,
        Site::Receiver(Receiver::written(host_int)),
    )
    .expect("dispatched emit");
    assert_eq!(dispatched.params, vec![int_ty]);
    assert_eq!(dispatched.result.probe(), int_ty);

    // Site::Receiver(StringHost) walks superclass Host<String> and substitutes T -> String.
    let str_host_ty = applied_ty(ctx.db, str_host_id, &[], Nullability::NotNull);
    let via_sub = declared_candidate(
        &ctx,
        &emit_name,
        Site::Receiver(Receiver::written(str_host_ty)),
    )
    .expect("subclass dispatched emit");
    assert_eq!(via_sub.params, vec![str_ty]);
    assert_eq!(via_sub.result.probe(), str_ty);

    // Non-extension member retains all declared value parameters intact.
    let plain_name = ResolvedName::Member {
        owner: host_id,
        member_index: plain_idx,
    };
    let plain_cand = declared_candidate(
        &ctx,
        &plain_name,
        Site::Receiver(Receiver::written(host_int)),
    )
    .expect("plain member");
    assert_eq!(plain_cand.params, vec![int_ty, int_ty]);
    assert_eq!(plain_cand.result.probe(), int_ty);
}

#[test]
fn declared_candidate_preserves_own_type_params_varargs_and_handles_java_and_non_callables() {
    let (mut db, ksf) = TestDb::single_kotlin(
        "class Box\n\
         class Host {\n\
             fun <U> Box.mapAll(vararg items: U): U = items[0]\n\
         }\n\
         fun caller(x: Int) {}\n",
    );
    let (_jsf, _) = db.add_java(
        "class JavaOps {\n\
             static String combine(String a, int b) { return a; }\n\
         }\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    add_java_lang_stubs(&mut db);
    db.seal_workspace();

    let ctx = context_for(db.db(), ksf, 2, 0);
    let host_id = resolve_class(ctx.db, "", "Host");
    let map_idx = member_index_named(ctx.db, host_id, "mapAll");
    let map_cand = declared_candidate(
        &ctx,
        &ResolvedName::Member {
            owner: host_id,
            member_index: map_idx,
        },
        Site::Declared,
    )
    .expect("generic vararg extension");
    assert!(map_cand.is_generic());
    assert!(map_cand.varargs);
    assert_eq!(map_cand.params.len(), 1);

    // Java static method is not a Kotlin file facade, so all parameters remain intact.
    let java_ops = resolve_class(ctx.db, "", "JavaOps");
    let combine_idx = member_index_named(ctx.db, java_ops, "combine");
    let java_cand = declared_candidate(
        &ctx,
        &ResolvedName::Member {
            owner: java_ops,
            member_index: combine_idx,
        },
        Site::Declared,
    )
    .expect("java static method");
    assert_eq!(java_cand.params.len(), 2);

    // Non-callable ResolvedNames yield None.
    let x_binding = binding_named(&ctx, "x");
    assert!(declared_candidate(&ctx, &ResolvedName::Error, Site::Declared).is_none());
    assert!(declared_candidate(&ctx, &ResolvedName::Type(host_id), Site::Declared).is_none());
    assert!(declared_candidate(&ctx, &ResolvedName::Local(x_binding), Site::Declared).is_none());
}

// ── candidate ──────────────────────────────────────────────────────────────

#[test]
fn candidate_handles_local_extension_and_plain_function_values_and_rejects_non_callable() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Target\n\
         fun caller(extFn: Target.(Int) -> String, plainFn: (Int, String) -> Boolean, num: Int) {\n\
             extFn(1)\n\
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
    let bool_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Boolean"),
        &[],
        Nullability::NotNull,
    );
    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));

    let b_ext = binding_named(&ctx, "extFn");
    let b_plain = binding_named(&ctx, "plainFn");
    let b_num = binding_named(&ctx, "num");
    ctx.binding_types.insert(
        b_ext,
        InferTy::Resolved(fn_ty(ctx.db, Some(target_ty), &[int_ty], str_ty, false)),
    );
    ctx.binding_types.insert(
        b_plain,
        InferTy::Resolved(fn_ty(ctx.db, None, &[int_ty, str_ty], bool_ty, false)),
    );
    ctx.binding_types.insert(b_num, InferTy::Resolved(int_ty));

    // Extension function value strips the receiver from `params` and records `extended`.
    let ext_cand = candidate(
        &ctx,
        call_expr,
        &Reached::declared(ResolvedName::Local(b_ext)),
    )
    .expect("local ext fn value");
    assert_eq!(ext_cand.method_name.as_str(), "invoke");
    assert_eq!(ext_cand.params, vec![int_ty]);
    assert_eq!(ext_cand.extended, Some(target_ty));
    assert_eq!(ext_cand.result.probe(), str_ty);

    // Plain function value keeps all params and leaves `extended` as None.
    let plain_cand = candidate(
        &ctx,
        call_expr,
        &Reached::declared(ResolvedName::Local(b_plain)),
    )
    .expect("local plain fn value");
    assert_eq!(plain_cand.params, vec![int_ty, str_ty]);
    assert!(plain_cand.extended.is_none());
    assert_eq!(plain_cand.result.probe(), bool_ty);

    // Non-callable local returns None.
    assert!(
        candidate(
            &ctx,
            call_expr,
            &Reached::declared(ResolvedName::Local(b_num))
        )
        .is_none()
    );
}

#[test]
fn candidate_handles_captured_extension_function_value_and_dispatched_member_extension() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Target\n\
         class Host<T> {\n\
             fun Target.send(v: T): T = v\n\
         }\n\
         interface Action { fun run() }\n\
         fun outer(capturedExt: Target.(String) -> Int): Action {\n\
             return object : Action {\n\
                 override fun run() {\n\
                     capturedExt(\"hi\")\n\
                 }\n\
             }\n\
         }\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();

    let outer_ctx = context_for(db.db(), sf, 3, 0);
    let cap_binding = binding_named(&outer_ctx, "capturedExt");
    let run_loc = inner_class_bodies(db.db(), outer_ctx.func, InnerClass::Anonymous(0))
        .into_iter()
        .next()
        .expect("Action.run body");
    let mut inner_ctx = context_for_loc(db.db(), sf, run_loc);

    let target_ty = applied_ty(
        inner_ctx.db,
        resolve_class(inner_ctx.db, "", "Target"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        inner_ctx.db,
        resolve_class(inner_ctx.db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let int_ty = applied_ty(
        inner_ctx.db,
        resolve_class(inner_ctx.db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let call_expr = find_expr(&inner_ctx, |e| matches!(e, Expr::Call { .. }));

    // Missing captured binding in live_pcla_ancestors returns None (no enclosing inference).
    let captured_name = ResolvedName::Captured {
        owner: outer_ctx.func,
        binding: cap_binding,
    };
    let mut bindings = FxHashMap::default();
    bindings.insert(
        cap_binding,
        fn_ty(inner_ctx.db, Some(target_ty), &[str_ty], int_ty, false),
    );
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

    let cap_cand = candidate(&inner_ctx, call_expr, &Reached::declared(captured_name))
        .expect("captured ext fn value");
    assert_eq!(cap_cand.params, vec![str_ty]);
    assert_eq!(cap_cand.extended, Some(target_ty));
    assert_eq!(cap_cand.result.probe(), int_ty);

    // Dispatched member extension uses `name.site(ctx)` to substitute `Host<String>`.
    let host_id = resolve_class(inner_ctx.db, "", "Host");
    let send_idx = member_index_named(inner_ctx.db, host_id, "send");
    let host_str = applied_ty(
        inner_ctx.db,
        host_id,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let reached = Reached::through(
        &inner_ctx,
        ResolvedName::Member {
            owner: host_id,
            member_index: send_idx,
        },
        host_str,
    );
    let dispatched = candidate(&inner_ctx, call_expr, &reached).expect("dispatched send");
    assert_eq!(dispatched.params, vec![str_ty]);
    assert_eq!(dispatched.result.probe(), str_ty);
}
