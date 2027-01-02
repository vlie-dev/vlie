// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_inference_candidate_preparation::java_property_value`.

use vlie_declaration_index::declared_nested_type_id;
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::Expr;
use vlie_inference_candidate_preparation::java_property_lookup::{
    JavaPropertyOps as _, find, read,
};
use vlie_inference_candidate_preparation::java_property_value::call_value;
use vlie_inference_receiver_lookup::java_accessor_shapes::Getters;
use vlie_salsa::TestDb;
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, context_for, find_all_exprs_sorted,
    find_expr, member_index_named, resolve_class,
};

fn setup_db() -> TestDb {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    db
}

#[test]
fn call_value_records_getter_resolution_receiver_and_property_call_flag() {
    let mut db = setup_db();
    db.add_java(
        "package p;\n\
         import java.util.function.Supplier;\n\
         public class Runner {\n\
             public Runnable getAction() { return null; }\n\
             public Supplier<String> getFactory() { return null; }\n\
         }\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         fun trigger(r: Runner) {\n\
             r.action()\n\
             r.factory()\n\
         }\n",
    );
    db.seal_workspace();

    let mut ctx = context_for(db.db(), kt_sf, 0, 0);
    let calls = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Call { .. }));
    assert_eq!(calls.len(), 2);

    let runner = resolve_class(db.db(), "p", "Runner");
    let recv = applied_ty(db.db(), runner, &[], Nullability::NotNull);

    let action = find(&ctx, calls[0], recv, "action", Getters::Any).expect("action");
    let action_member = action.getter_member();
    call_value(&mut ctx, calls[0], &action);

    assert_eq!(
        ctx.in_progress.call_resolutions.get(calls[0]),
        Some(&Some(action_member))
    );
    assert_eq!(
        ctx.in_progress.dispatch_receiver_types.get(&calls[0]),
        Some(&recv)
    );
    assert!(ctx.java_property_calls.contains(&calls[0]));
    assert!(!ctx.java_properties.contains_key(&calls[0]));
    assert!(ctx.in_progress.diagnostics.is_empty());

    let factory = find(&ctx, calls[1], recv, "factory", Getters::Any).expect("factory");
    let factory_member = factory.getter_member();
    call_value(&mut ctx, calls[1], &factory);

    assert_eq!(
        ctx.in_progress.call_resolutions.get(calls[1]),
        Some(&Some(factory_member))
    );
    assert_eq!(
        ctx.in_progress.dispatch_receiver_types.get(&calls[1]),
        Some(&recv)
    );
    assert!(ctx.java_property_calls.contains(&calls[1]));
    assert_eq!(ctx.java_property_calls.len(), 2);
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn call_value_reports_inaccessible_getter_and_still_records_call_state() {
    let mut db = setup_db();
    db.add_java(
        "package secret;\n\
         public class Gate {\n\
             private Runnable getPrivateHook() { return null; }\n\
             Runnable getPackageHook() { return null; }\n\
             protected Runnable getProtectedHook() { return null; }\n\
         }\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package app\n\
         import secret.Gate\n\
         fun invokeHidden(g: Gate) {\n\
             g.privateHook()\n\
             g.packageHook()\n\
             g.protectedHook()\n\
         }\n",
    );
    db.seal_workspace();

    let mut ctx = context_for(db.db(), kt_sf, 0, 0);
    let calls = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Call { .. }));
    assert_eq!(calls.len(), 3);

    let gate = resolve_class(db.db(), "secret", "Gate");
    let recv = applied_ty(db.db(), gate, &[], Nullability::NotNull);

    for (idx, name) in ["privateHook", "packageHook", "protectedHook"]
        .into_iter()
        .enumerate()
    {
        let prop = find(&ctx, calls[idx], recv, name, Getters::Any)
            .unwrap_or_else(|| panic!("expected hidden getter `{name}`"));
        assert!(prop.is_hidden(&ctx));
        let member = prop.getter_member();

        let diag_before = ctx.in_progress.diagnostics.len();
        call_value(&mut ctx, calls[idx], &prop);

        assert_eq!(
            ctx.in_progress.call_resolutions.get(calls[idx]),
            Some(&Some(member))
        );
        assert_eq!(
            ctx.in_progress.dispatch_receiver_types.get(&calls[idx]),
            Some(&recv)
        );
        assert!(ctx.java_property_calls.contains(&calls[idx]));
        assert_eq!(ctx.in_progress.diagnostics.len(), diag_before + 1);
        assert_eq!(
            ctx.in_progress.diagnostics.last().expect("diag").kind,
            DiagnosticKind::KInvisibleReference
        );
    }
}

#[test]
fn call_value_distinguishes_inherited_owner_from_subclass_dispatch_receiver() {
    let mut db = setup_db();
    db.add_java(
        "package p;\n\
         public class BaseCallbacks {\n\
             public Runnable getOnFinish() { return null; }\n\
         }\n\
         public class SubCallbacks extends BaseCallbacks {}\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         fun run(s: SubCallbacks) { s.onFinish() }\n",
    );
    db.seal_workspace();

    let mut ctx = context_for(db.db(), kt_sf, 0, 0);
    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));

    let base = resolve_class(db.db(), "p", "BaseCallbacks");
    let sub = resolve_class(db.db(), "p", "SubCallbacks");
    let sub_recv = applied_ty(db.db(), sub, &[], Nullability::NotNull);

    let prop = find(&ctx, call_expr, sub_recv, "onFinish", Getters::Any).expect("onFinish");
    let expected_member = (base, member_index_named(db.db(), base, "getOnFinish"));
    assert_eq!(prop.getter_member(), expected_member);

    call_value(&mut ctx, call_expr, &prop);
    assert_eq!(
        ctx.in_progress.call_resolutions.get(call_expr),
        Some(&Some(expected_member))
    );
    assert_eq!(
        ctx.in_progress.dispatch_receiver_types.get(&call_expr),
        Some(&sub_recv)
    );
    assert!(ctx.java_property_calls.contains(&call_expr));
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn call_value_handles_generic_receiver_and_direct_record_component() {
    let mut db = setup_db();
    db.add_java(
        "package p;\n\
         import java.util.function.Function;\n\
         public class Mapper<A, B> {\n\
             public Function<A, B> getTransform() { return null; }\n\
         }\n\
         public record Task(Runnable work) {}\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         fun execute(m: Mapper<String, Int>, t: Task) {\n\
             m.transform()\n\
             t.work()\n\
         }\n",
    );
    db.seal_workspace();

    let mut ctx = context_for(db.db(), kt_sf, 0, 0);
    let calls = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Call { .. }));
    assert_eq!(calls.len(), 2);

    let mapper = resolve_class(db.db(), "p", "Mapper");
    let kt_str = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let kt_int = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let mapper_recv = applied_ty(
        db.db(),
        mapper,
        &[TypeArg::Invariant(kt_str), TypeArg::Invariant(kt_int)],
        Nullability::NotNull,
    );

    let transform =
        find(&ctx, calls[0], mapper_recv, "transform", Getters::Any).expect("transform");
    call_value(&mut ctx, calls[0], &transform);
    assert_eq!(
        ctx.in_progress.call_resolutions.get(calls[0]),
        Some(&Some((
            mapper,
            member_index_named(db.db(), mapper, "getTransform")
        )))
    );
    assert_eq!(
        ctx.in_progress.dispatch_receiver_types.get(&calls[0]),
        Some(&mapper_recv)
    );
    assert!(ctx.java_property_calls.contains(&calls[0]));

    let task = resolve_class(db.db(), "p", "Task");
    let task_recv = applied_ty(db.db(), task, &[], Nullability::NotNull);
    let work =
        find(&ctx, calls[1], task_recv, "work", Getters::Any).expect("record component work");
    assert!(work.direct);
    call_value(&mut ctx, calls[1], &work);
    assert_eq!(
        ctx.in_progress.call_resolutions.get(calls[1]),
        Some(&Some(work.getter_member()))
    );
    assert_eq!(
        ctx.in_progress.dispatch_receiver_types.get(&calls[1]),
        Some(&task_recv)
    );
    assert!(ctx.java_property_calls.contains(&calls[1]));
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn call_value_handles_kotlin_override_of_java_getter_and_inner_class_receiver() {
    let mut db = setup_db();
    db.add_java(
        "package p;\n\
         public class JavaHooks {\n\
             public Runnable getCallback() { return null; }\n\
         }\n\
         public class Host<T> {\n\
             public class Slot {\n\
                 public T getHandler() { return null; }\n\
             }\n\
         }\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         class KtHooks : JavaHooks() {\n\
             override fun getCallback(): Runnable = null!!\n\
         }\n\
         fun trigger(h: KtHooks) {\n\
             h.callback()\n\
             h.callback()\n\
         }\n",
    );
    db.seal_workspace();

    let mut ctx = context_for(db.db(), kt_sf, 1, 0);
    let calls = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Call { .. }));
    assert_eq!(calls.len(), 2);

    let kt_hooks = resolve_class(db.db(), "p", "KtHooks");
    let hooks_recv = applied_ty(db.db(), kt_hooks, &[], Nullability::NotNull);
    let cb = find(&ctx, calls[0], hooks_recv, "callback", Getters::Any).expect("callback");
    assert_eq!(
        cb.getter_member(),
        (
            kt_hooks,
            member_index_named(db.db(), kt_hooks, "getCallback")
        )
    );

    call_value(&mut ctx, calls[0], &cb);
    assert_eq!(
        ctx.in_progress.call_resolutions.get(calls[0]),
        Some(&Some(cb.getter_member()))
    );
    assert!(ctx.java_property_calls.contains(&calls[0]));

    let host = resolve_class(db.db(), "p", "Host");
    let slot = declared_nested_type_id(db.db(), host, "Slot").expect("Slot");
    let runnable = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "Runnable"),
        &[],
        Nullability::NotNull,
    );
    let host_ty = applied_ty(
        db.db(),
        host,
        &[TypeArg::Invariant(runnable)],
        Nullability::NotNull,
    );
    let slot_recv = Type::new(
        db.db(),
        TypeKind::Applied {
            base: slot,
            args: Box::new([]),
            outer: Some(host_ty),
        },
        Nullability::NotNull,
    );
    let handler = find(&ctx, calls[1], slot_recv, "handler", Getters::Any).expect("handler");
    call_value(&mut ctx, calls[1], &handler);
    assert_eq!(
        ctx.in_progress.call_resolutions.get(calls[1]),
        Some(&Some((
            slot,
            member_index_named(db.db(), slot, "getHandler")
        )))
    );
    assert_eq!(
        ctx.in_progress.dispatch_receiver_types.get(&calls[1]),
        Some(&slot_recv)
    );
    assert!(ctx.java_property_calls.contains(&calls[1]));
}

#[test]
fn call_value_is_idempotent_and_distinct_from_property_read() {
    let mut db = setup_db();
    db.add_java(
        "package p;\n\
         public class Actions {\n\
             public Runnable getStep() { return null; }\n\
         }\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         fun mix(a: Actions) {\n\
             val r = a.step\n\
             a.step()\n\
         }\n",
    );
    db.seal_workspace();

    let mut ctx = context_for(db.db(), kt_sf, 0, 0);
    let read_expr = find_expr(&ctx, |e| matches!(e, Expr::FieldAccess { .. }));
    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));

    let actions = resolve_class(db.db(), "p", "Actions");
    let recv = applied_ty(db.db(), actions, &[], Nullability::NotNull);

    let read_prop = find(&ctx, read_expr, recv, "step", Getters::Any).expect("read step");
    let _ = read(&mut ctx, read_expr, read_prop);

    let call_prop = find(&ctx, call_expr, recv, "step", Getters::Any).expect("call step");
    call_value(&mut ctx, call_expr, &call_prop);
    call_value(&mut ctx, call_expr, &call_prop);

    assert!(ctx.java_properties.contains_key(&read_expr));
    assert!(!ctx.java_property_calls.contains(&read_expr));
    assert!(ctx.java_property_calls.contains(&call_expr));
    assert!(!ctx.java_properties.contains_key(&call_expr));
    assert_eq!(ctx.java_property_calls.len(), 1);
    assert!(ctx.in_progress.diagnostics.is_empty());
}
