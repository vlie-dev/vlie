// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `accessible_property`, `member_invokes`, `member_value_before`,
//! `own_property`, `refused_receiver_function_properties`, and `takes_callback_shapes`.

use std::cell::Cell;

use vlie_hir_queries::{Expr, FunctionLoc};
use vlie_inference_candidate_mapping::property_invoke_candidates::{
    accessible_property, member_invokes, member_value_before, own_property,
    refused_receiver_function_properties, takes_callback_shapes,
};
use vlie_inference_candidate_preparation::java_property_lookup::JavaPropertyOps as _;
use vlie_inference_context::state::{Candidate, Site};
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TestDb;
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, context_for, find_all_exprs_sorted,
    find_expr, fn_ty, make_candidate, member_index_named, prim_ty, resolve_class,
};

use super::{bind_lambda_receiver_at, call_args_of, context_for_loc, make_receiver_call};

#[test]
fn accessible_property_finds_public_and_inherited_java_getters_and_skips_private_void_and_kotlin() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    db.add_java(
        "package p;\n\
         public class BaseBean {\n\
             public String getBaseLabel() { return \"\"; }\n\
         }\n\
         public class Bean extends BaseBean {\n\
             public Runnable getAction() { return null; }\n\
             public boolean isReady() { return true; }\n\
             private Runnable getSecret() { return null; }\n\
             public void getNothing() {}\n\
         }\n",
    );
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class KtBean {\n\
             fun getAction(): () -> Unit = {}\n\
         }\n\
         fun caller(b: Bean) { b.action() }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let base_bean = resolve_class(d, "p", "BaseBean");
    let bean = resolve_class(d, "p", "Bean");
    let kt_bean = resolve_class(d, "p", "KtBean");
    let ctx = context_for(d, sf, 1, 0);
    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let bean_ty = applied_ty(d, bean, &[], Nullability::NotNull);
    let kt_bean_ty = applied_ty(d, kt_bean, &[], Nullability::NotNull);

    let action_call = make_receiver_call(call_expr, "action", &[]);
    let prop = accessible_property(&ctx, &action_call, bean_ty).expect("public Java getter");
    assert_eq!(prop.name().as_str(), "action");
    assert_eq!(
        prop.getter_member(),
        (bean, member_index_named(d, bean, "getAction"))
    );

    let inherited_call = make_receiver_call(call_expr, "baseLabel", &[]);
    let inherited =
        accessible_property(&ctx, &inherited_call, bean_ty).expect("inherited Java getter");
    assert_eq!(
        inherited.getter_member(),
        (base_bean, member_index_named(d, base_bean, "getBaseLabel"))
    );

    let ready_call = make_receiver_call(call_expr, "isReady", &[]);
    assert!(accessible_property(&ctx, &ready_call, bean_ty).is_some());

    let secret_call = make_receiver_call(call_expr, "secret", &[]);
    assert!(accessible_property(&ctx, &secret_call, bean_ty).is_none());

    let void_call = make_receiver_call(call_expr, "nothing", &[]);
    assert!(accessible_property(&ctx, &void_call, bean_ty).is_none());

    assert!(accessible_property(&ctx, &action_call, kt_bean_ty).is_none());
    assert!(accessible_property(&ctx, &action_call, prim_ty(d, PrimitiveType::Int)).is_none());
}

#[test]
fn member_invokes_returns_overloads_generics_inheritance_and_accessibility_flags() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         open class BaseCallable<T> {\n\
             operator fun invoke(x: T): T = x\n\
         }\n\
         class SubCallable : BaseCallable<String>() {\n\
             operator fun invoke(): Int = 1\n\
             private operator fun invoke(a: Int, b: Int): Int = a\n\
             fun inside(s: SubCallable) { s() }\n\
         }\n\
         class Plain\n\
         fun caller(s: SubCallable) { s() }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let sub = resolve_class(d, "p", "SubCallable");
    let plain = resolve_class(d, "p", "Plain");
    let string_tid = resolve_class(d, "kotlin", "String");
    let str_ty = applied_ty(d, string_tid, &[], Nullability::NotNull);
    let ctx = context_for(d, sf, 3, 0);
    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let call = make_receiver_call(call_expr, "invoke", &[]);
    let sub_ty = applied_ty(d, sub, &[], Nullability::NotNull);

    let invokes = member_invokes(&ctx, &call, sub_ty);
    assert_eq!(invokes.len(), 3);
    let accessible_count = invokes.iter().filter(|(_, acc)| *acc).count();
    let hidden_count = invokes.iter().filter(|(_, acc)| !*acc).count();
    assert_eq!(accessible_count, 2);
    assert_eq!(hidden_count, 1);
    assert!(
        invokes
            .iter()
            .any(|(c, acc)| *acc && c.params == vec![str_ty])
    );

    let plain_ty = applied_ty(d, plain, &[], Nullability::NotNull);
    assert!(member_invokes(&ctx, &call, plain_ty).is_empty());
    assert!(member_invokes(&ctx, &call, Type::new_error(d)).is_empty());

    let inside_ctx = context_for(d, sf, 1, member_index_named(d, sub, "inside"));
    let inside_call_expr = find_expr(&inside_ctx, |e| matches!(e, Expr::Call { .. }));
    let inside_call = make_receiver_call(inside_call_expr, "invoke", &[]);
    let inside_invokes = member_invokes(&inside_ctx, &inside_call, sub_ty);
    assert_eq!(inside_invokes.len(), 3);
    assert!(inside_invokes.iter().all(|(_, acc)| *acc));
}

#[test]
fn own_property_handles_accessible_rejected_hidden_inherited_static_and_missing() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    db.add_java(
        "package p;\n\
         public class JHolder {\n\
             public static int STATIC_VAL = 1;\n\
             public int instVal = 2;\n\
         }\n",
    );
    let (sf, _) = db.add_kotlin(
        "package p\n\
         open class Base {\n\
             val inherited: String = \"ok\"\n\
         }\n\
         class Holder : Base() {\n\
             val openVal: Int = 1\n\
             private val hiddenVal: Int = 2\n\
             val untypedSelf = untypedSelf\n\
         }\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let base = resolve_class(d, "p", "Base");
    let holder = resolve_class(d, "p", "Holder");
    let jholder = resolve_class(d, "p", "JHolder");
    let int_tid = resolve_class(d, "kotlin", "Int");
    let string_tid = resolve_class(d, "kotlin", "String");
    let ctx = context_for(d, sf, 2, 0);
    let holder_ty = applied_ty(d, holder, &[], Nullability::NotNull);
    let jholder_ty = applied_ty(d, jholder, &[], Nullability::NotNull);

    let (open_name, open_ty) =
        own_property(&ctx, "openVal", holder_ty, &|_| true).expect("openVal");
    assert_eq!(
        open_name,
        ResolvedName::Extension {
            receiver: holder,
            member_index: member_index_named(d, holder, "openVal"),
        }
    );
    assert_eq!(open_ty, applied_ty(d, int_tid, &[], Nullability::NotNull));

    assert!(own_property(&ctx, "openVal", holder_ty, &|_| false).is_none());

    let applies_called = Cell::new(false);
    assert!(
        own_property(&ctx, "hiddenVal", holder_ty, &|_| {
            applies_called.set(true);
            true
        })
        .is_none()
    );
    assert!(!applies_called.get());

    let (inh_name, inh_ty) =
        own_property(&ctx, "inherited", holder_ty, &|_| true).expect("inherited");
    assert_eq!(
        inh_name,
        ResolvedName::Extension {
            receiver: base,
            member_index: member_index_named(d, base, "inherited"),
        }
    );
    assert_eq!(inh_ty, applied_ty(d, string_tid, &[], Nullability::NotNull));

    assert!(own_property(&ctx, "untypedSelf", holder_ty, &|_| true).is_none());
    assert!(own_property(&ctx, "absent", holder_ty, &|_| true).is_none());
    assert!(own_property(&ctx, "STATIC_VAL", jholder_ty, &|_| true).is_none());
    assert!(own_property(&ctx, "instVal", jholder_ty, &|_| true).is_some());
}

#[test]
fn member_value_before_stops_at_local_captured_competing_owner_and_dispatch() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, file_id) = db.add_kotlin(
        "package p\n\
         class Scope {\n\
             val f: () -> Int = { 1 }\n\
         }\n\
         class Outer {\n\
             val f: () -> String = { \"\" }\n\
             fun run(x: Int) {\n\
                 val g = { f() }\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let scope = resolve_class(d, "p", "Scope");
    let outer = resolve_class(d, "p", "Outer");
    let scope_f = member_index_named(d, scope, "f");
    let outer_f = member_index_named(d, outer, "f");
    let run_idx = member_index_named(d, outer, "run");
    let mut ctx = context_for(d, sf, 1, run_idx);
    let scope_ty = applied_ty(d, scope, &[], Nullability::NotNull);
    bind_lambda_receiver_at(&mut ctx, 0, scope_ty);
    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let binding = ctx
        .bwsm
        .body
        .bindings
        .iter()
        .next()
        .map(|(id, _)| id)
        .expect("param binding");

    assert!(
        member_value_before(
            &ctx,
            call_expr,
            "f",
            &[ResolvedName::Local(binding)],
            None,
            &|_| true
        )
        .is_none()
    );
    assert!(
        member_value_before(
            &ctx,
            call_expr,
            "f",
            &[ResolvedName::Captured {
                owner: ctx.func,
                binding,
            }],
            None,
            &|_| true
        )
        .is_none()
    );

    let (inner_hit, _) = member_value_before(
        &ctx,
        call_expr,
        "f",
        &[ResolvedName::Member {
            owner: outer,
            member_index: outer_f,
        }],
        None,
        &|_| true,
    )
    .expect("lambda receiver precedes outer competing member");
    assert_eq!(
        inner_hit,
        ResolvedName::Extension {
            receiver: scope,
            member_index: scope_f,
        }
    );

    assert!(
        member_value_before(
            &ctx,
            call_expr,
            "f",
            &[ResolvedName::Extension {
                receiver: scope,
                member_index: scope_f,
            }],
            None,
            &|_| true,
        )
        .is_none()
    );

    assert!(member_value_before(&ctx, call_expr, "f", &[], Some(scope_ty), &|_| true).is_none());

    let (outer_hit, _) = member_value_before(
        &ctx,
        call_expr,
        "f",
        &[ResolvedName::TopLevelFn {
            file: file_id,
            item_index: 0,
        }],
        None,
        &|ty| matches!(ty.kind(d), TypeKind::Function { ret, .. } if matches!(ret.kind(d), TypeKind::Applied { base, .. } if *base == resolve_class(d, "kotlin", "String"))),
    )
    .expect("falls through rejected inner receiver to outer receiver");
    assert_eq!(
        outer_hit,
        ResolvedName::Extension {
            receiver: outer,
            member_index: outer_f,
        }
    );
}

#[test]
fn refused_receiver_function_properties_collects_only_receiver_functions_innermost_first() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Scope {\n\
             val block: String.() -> Int = { 1 }\n\
             private val secret: String.() -> Int = { 2 }\n\
         }\n\
         class Outer {\n\
             val block: Int.() -> String = { \"\" }\n\
             val plain: (String) -> Int = { 1 }\n\
             val number: Int = 42\n\
             inner class Inner {\n\
                 val block: Boolean.() -> Unit = {}\n\
                 fun work() {\n\
                     val g = { block() }\n\
                 }\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let scope = resolve_class(d, "p", "Scope");
    let outer = resolve_class(d, "p", "Outer");
    let inner =
        vlie_declaration_index::declared_nested_type_id(d, outer, "Inner").expect("Inner class");
    let tree = vlie_item_tree::queries::item_tree(d, sf);
    let inner_loc =
        vlie_declaration_index::locate_class_path(tree, &inner.fqn(d).class_path).expect("loc");
    let work_idx = member_index_named(d, inner, "work");
    let func = FunctionLoc::of_member(d, sf.file_id(d), inner_loc, work_idx);
    let mut ctx = context_for_loc(d, sf, func);
    let scope_ty = applied_ty(d, scope, &[], Nullability::NotNull);
    bind_lambda_receiver_at(&mut ctx, 0, scope_ty);
    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));

    let props = refused_receiver_function_properties(&ctx, call_expr, "block");
    assert_eq!(props.len(), 3);
    assert_eq!(
        props[0].0,
        ResolvedName::Extension {
            receiver: scope,
            member_index: member_index_named(d, scope, "block"),
        }
    );
    assert_eq!(
        props[1].0,
        ResolvedName::Extension {
            receiver: inner,
            member_index: member_index_named(d, inner, "block"),
        }
    );
    assert_eq!(
        props[2].0,
        ResolvedName::Extension {
            receiver: outer,
            member_index: member_index_named(d, outer, "block"),
        }
    );

    assert!(refused_receiver_function_properties(&ctx, call_expr, "plain").is_empty());
    assert!(refused_receiver_function_properties(&ctx, call_expr, "number").is_empty());
    assert!(refused_receiver_function_properties(&ctx, call_expr, "secret").is_empty());
}

#[test]
fn takes_callback_shapes_validates_kotlin_argument_mapping_and_lambda_arity() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Api {\n\
             fun acceptTwo(fn: (Int, Int) -> Int, tag: Int = 0): Int = 0\n\
             fun acceptZero(fn: () -> Int): Int = 0\n\
         }\n\
         fun caller(a: Api) {\n\
             a.acceptTwo({ x, y -> x })\n\
             a.acceptTwo(fn = { x, y -> x })\n\
             a.acceptTwo(wrong = { x, y -> x })\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let api = resolve_class(d, "p", "Api");
    let accept_two_idx = member_index_named(d, api, "acceptTwo");
    let accept_zero_idx = member_index_named(d, api, "acceptZero");
    let ctx = context_for(d, sf, 1, 0);
    let calls = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Call { .. }));
    assert_eq!(calls.len(), 3);

    let cand_two = Candidate::of(
        &ctx,
        &ResolvedName::Member {
            owner: api,
            member_index: accept_two_idx,
        },
        Site::Declared,
    )
    .expect("acceptTwo candidate");
    let cand_zero = Candidate::of(
        &ctx,
        &ResolvedName::Member {
            owner: api,
            member_index: accept_zero_idx,
        },
        Site::Declared,
    )
    .expect("acceptZero candidate");

    let call_pos = make_receiver_call(calls[0], "acceptTwo", call_args_of(&ctx, calls[0]));
    assert!(takes_callback_shapes(&ctx, &call_pos, cand_two.clone()));
    assert!(!takes_callback_shapes(&ctx, &call_pos, cand_zero));

    let call_named = make_receiver_call(calls[1], "acceptTwo", call_args_of(&ctx, calls[1]));
    assert!(takes_callback_shapes(&ctx, &call_named, cand_two.clone()));

    let call_bad_name = make_receiver_call(calls[2], "acceptTwo", call_args_of(&ctx, calls[2]));
    assert!(!takes_callback_shapes(&ctx, &call_bad_name, cand_two));
}

#[test]
fn takes_callback_shapes_validates_java_lambda_arity_against_functional_interfaces() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    let (sf, _) = db.add_java(
        "package p;\n\
         import java.util.function.BiFunction;\n\
         import java.util.function.Supplier;\n\
         public class JCall {\n\
             void m(JCall c) {\n\
                 c.run((a, b) -> a);\n\
             }\n\
             void run(BiFunction<String, String, String> f) {}\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let jcall = resolve_class(d, "p", "JCall");
    let bi_fn = resolve_class(d, "java.util.function", "BiFunction");
    let supplier = resolve_class(d, "java.util.function", "Supplier");
    let string_tid = resolve_class(d, "java.lang", "String");
    let m_idx = member_index_named(d, jcall, "m");
    let run_idx = member_index_named(d, jcall, "run");
    let ctx = context_for(d, sf, 0, m_idx);
    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let args = call_args_of(&ctx, call_expr);
    let call = make_receiver_call(call_expr, "run", args);

    let str_ty = applied_ty(d, string_tid, &[], Nullability::Unknown);
    let unit_ty = Type::new(d, TypeKind::Unit, Nullability::NotNull);
    let bi_ty = applied_ty(
        d,
        bi_fn,
        &[
            TypeArg::Invariant(str_ty),
            TypeArg::Invariant(str_ty),
            TypeArg::Invariant(str_ty),
        ],
        Nullability::Unknown,
    );
    let sup_ty = applied_ty(
        d,
        supplier,
        &[TypeArg::Invariant(str_ty)],
        Nullability::Unknown,
    );
    let name = ResolvedName::Member {
        owner: jcall,
        member_index: run_idx,
    };

    let bi_cand = make_candidate(name.clone(), "run", vec![bi_ty], unit_ty);
    let sup_cand = make_candidate(name, "run", vec![sup_ty], unit_ty);
    assert!(takes_callback_shapes(&ctx, &call, bi_cand));
    assert!(!takes_callback_shapes(&ctx, &call, sup_cand));
}

#[test]
fn takes_callback_shapes_rejects_arity_overflow_for_fixed_arity_candidate() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Host {\n\
             fun one(f: () -> Int): Int = 0\n\
         }\n\
         fun caller(h: Host) { h.one({ 1 }, { 2 }) }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let host = resolve_class(d, "p", "Host");
    let int_tid = resolve_class(d, "kotlin", "Int");
    let one_idx = member_index_named(d, host, "one");
    let ctx = context_for(d, sf, 1, 0);
    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let args = call_args_of(&ctx, call_expr);
    let call = make_receiver_call(call_expr, "one", args);
    let int_ty = applied_ty(d, int_tid, &[], Nullability::NotNull);
    let zero_fn = fn_ty(d, None, &[], int_ty, false);
    let cand = make_candidate(
        ResolvedName::Member {
            owner: host,
            member_index: one_idx,
        },
        "one",
        vec![zero_fn],
        int_ty,
    );
    assert!(!takes_callback_shapes(&ctx, &call, cand));
}
