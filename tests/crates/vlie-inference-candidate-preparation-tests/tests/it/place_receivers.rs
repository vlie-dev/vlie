// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated unit tests for `vlie_inference_candidate_preparation::place_receivers`.

use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::{
    BindingId, FunctionLoc, InnerClass, function_body, inner_class_bodies, local_class_type_id,
};
use vlie_inference_candidate_preparation::place_receivers::{delegated_local, dispatch_receiver};
use vlie_inference_context::context::InferenceContext;
use vlie_name_resolution::import_map::file_import_map;
use vlie_salsa::{Db, SourceFile, TestDb};
use vlie_type_model::{TypeArg, TypeKind};

use crate::common::{add_java_lang_stubs, add_kotlin_stdlib_stubs, context_for, resolve_class};

fn context_for_loc<'db>(
    db: &'db dyn Db,
    sf: SourceFile,
    func: FunctionLoc<'db>,
) -> InferenceContext<'db> {
    let bwsm = function_body(db, func);
    let fim = file_import_map(db, sf);
    InferenceContext::new(db, func, bwsm, fim)
}

fn binding_named<'db>(ctx: &InferenceContext<'db>, name: &str) -> BindingId<'db> {
    ctx.bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, b)| (b.name.as_str() == name).then_some(id))
        .unwrap_or_else(|| panic!("expected binding `{name}`"))
}

// ── delegated_local: current body ──────────────────────────────────────────

#[test]
fn delegated_local_distinguishes_delegated_and_plain_locals_in_same_body() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Box { operator fun getValue(thisRef: Any?, prop: Any?): Int = 1 }\n\
         class Host {\n\
             fun run(param: Int) {\n\
                 val delegatedVal by Box()\n\
                 var delegatedVar by Box()\n\
                 val plainVal = 1\n\
                 var plainVar = 2\n\
                 val fromParam = param\n\
             }\n\
         }\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 1, 0);

    let b_delegated_val = binding_named(&ctx, "delegatedVal");
    let b_delegated_var = binding_named(&ctx, "delegatedVar");
    let b_plain_val = binding_named(&ctx, "plainVal");
    let b_plain_var = binding_named(&ctx, "plainVar");
    let b_from_param = binding_named(&ctx, "fromParam");
    let b_param = binding_named(&ctx, "param");

    assert!(delegated_local(&ctx, ctx.func, b_delegated_val));
    assert!(delegated_local(&ctx, ctx.func, b_delegated_var));
    assert!(!delegated_local(&ctx, ctx.func, b_plain_val));
    assert!(!delegated_local(&ctx, ctx.func, b_plain_var));
    assert!(!delegated_local(&ctx, ctx.func, b_from_param));
    assert!(!delegated_local(&ctx, ctx.func, b_param));
}

#[test]
fn delegated_local_returns_false_for_lambda_param_loop_var_and_destructuring() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Pair(val a: Int, val b: Int) {\n\
             operator fun component1(): Int = a\n\
             operator fun component2(): Int = b\n\
         }\n\
         fun consume(f: (Int) -> Int) {}\n\
         fun probe(items: Array<Int>, p: Pair) {\n\
             consume { lamArg -> lamArg }\n\
             for (loopItem in items) {\n\
                 val inner = loopItem\n\
             }\n\
             val (first, second) = p\n\
         }\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 2, 0);

    for name in [
        "items", "p", "lamArg", "loopItem", "inner", "first", "second",
    ] {
        let binding = binding_named(&ctx, name);
        assert!(
            !delegated_local(&ctx, ctx.func, binding),
            "binding `{name}` should not be delegated",
        );
    }
}

#[test]
fn delegated_local_in_class_init_body_checks_init_local_vs_constructor_param() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Del { operator fun getValue(t: Any?, p: Any?): Int = 0 }\n\
         class Sample(val ctorProp: Int, ctorParam: String) {\n\
             init {\n\
                 val initDel by Del()\n\
                 val initPlain = ctorProp\n\
             }\n\
         }\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();

    let init_loc = FunctionLoc::class_init(db.db(), sf.file_id(db.db()), ItemLoc::top_level(1));
    let ctx = context_for_loc(db.db(), sf, init_loc);

    let b_ctor_prop = binding_named(&ctx, "ctorProp");
    let b_ctor_param = binding_named(&ctx, "ctorParam");
    let b_init_del = binding_named(&ctx, "initDel");
    let b_init_plain = binding_named(&ctx, "initPlain");

    assert!(!delegated_local(&ctx, ctx.func, b_ctor_prop));
    assert!(!delegated_local(&ctx, ctx.func, b_ctor_param));
    assert!(delegated_local(&ctx, ctx.func, b_init_del));
    assert!(!delegated_local(&ctx, ctx.func, b_init_plain));
}

#[test]
fn delegated_local_in_java_method_returns_false_for_locals_and_params() {
    let (mut db, sf) = TestDb::single_java(
        "class Sample {\n\
             int compute(int arg) {\n\
                 int local = arg + 1;\n\
                 return local;\n\
             }\n\
         }\n",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 0, 0);

    assert!(!delegated_local(&ctx, ctx.func, binding_named(&ctx, "arg")));
    assert!(!delegated_local(
        &ctx,
        ctx.func,
        binding_named(&ctx, "local")
    ));
}

// ── delegated_local: cross-body (owner != ctx.func) ────────────────────────

#[test]
fn delegated_local_cross_body_resolves_captured_local_from_enclosing_function() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Del { operator fun getValue(t: Any?, p: Any?): Int = 0 }\n\
         interface Action { fun go(): Int }\n\
         fun outer(arg: Int): Action {\n\
             val capturedDel by Del()\n\
             val capturedPlain = arg\n\
             return object : Action {\n\
                 override fun go(): Int = capturedDel + capturedPlain\n\
             }\n\
         }\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();

    let outer_ctx = context_for(db.db(), sf, 2, 0);
    let b_del = binding_named(&outer_ctx, "capturedDel");
    let b_plain = binding_named(&outer_ctx, "capturedPlain");
    let b_arg = binding_named(&outer_ctx, "arg");

    let inner_bodies = inner_class_bodies(db.db(), outer_ctx.func, InnerClass::Anonymous(0));
    let go_loc = inner_bodies
        .into_iter()
        .next()
        .expect("anonymous object method body");
    let inner_ctx = context_for_loc(db.db(), sf, go_loc);

    assert_ne!(inner_ctx.func, outer_ctx.func);
    assert!(delegated_local(&inner_ctx, outer_ctx.func, b_del));
    assert!(!delegated_local(&inner_ctx, outer_ctx.func, b_plain));
    assert!(!delegated_local(&inner_ctx, outer_ctx.func, b_arg));
}

#[test]
fn delegated_local_cross_body_works_between_sibling_top_level_functions() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Del { operator fun getValue(t: Any?, p: Any?): String = \"\" }\n\
         fun first() {\n\
             val x by Del()\n\
             val y = \"plain\"\n\
         }\n\
         fun second() {\n\
             val z = 1\n\
         }\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();

    let first_ctx = context_for(db.db(), sf, 1, 0);
    let second_ctx = context_for(db.db(), sf, 2, 0);
    let b_x = binding_named(&first_ctx, "x");
    let b_y = binding_named(&first_ctx, "y");

    assert_ne!(first_ctx.func, second_ctx.func);
    assert!(delegated_local(&second_ctx, first_ctx.func, b_x));
    assert!(!delegated_local(&second_ctx, first_ctx.func, b_y));
}

#[test]
fn delegated_local_in_local_class_method_queries_outer_owner_binding() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Del { operator fun getValue(t: Any?, p: Any?): Int = 0 }\n\
         fun make() {\n\
             var mutableDel by Del()\n\
             val regular = 42\n\
             class Local {\n\
                 fun read(): Int = mutableDel + regular\n\
             }\n\
         }\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();

    let outer_ctx = context_for(db.db(), sf, 1, 0);
    let b_del = binding_named(&outer_ctx, "mutableDel");
    let b_reg = binding_named(&outer_ctx, "regular");

    let local_bodies = inner_class_bodies(db.db(), outer_ctx.func, InnerClass::Local(0));
    let read_loc = local_bodies
        .into_iter()
        .find(|&loc| !vlie_hir_queries::is_default_constructor(db.db(), loc))
        .expect("local class read method");
    let local_ctx = context_for_loc(db.db(), sf, read_loc);

    assert!(delegated_local(&local_ctx, outer_ctx.func, b_del));
    assert!(!delegated_local(&local_ctx, outer_ctx.func, b_reg));
}

// ── dispatch_receiver: Kotlin classes, inheritance, generics, nesting ──────

#[test]
fn dispatch_receiver_matches_own_class_superclass_interface_and_rejects_unrelated() {
    let (mut db, sf) = TestDb::single_kotlin(
        "interface Marker\n\
         open class Base\n\
         class Child : Base(), Marker {\n\
             fun action() {}\n\
         }\n\
         class Unrelated\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 2, 0);

    let marker_id = resolve_class(ctx.db, "", "Marker");
    let base_id = resolve_class(ctx.db, "", "Base");
    let child_id = resolve_class(ctx.db, "", "Child");
    let unrelated_id = resolve_class(ctx.db, "", "Unrelated");

    let own = dispatch_receiver(&ctx, child_id).expect("own class");
    let from_base = dispatch_receiver(&ctx, base_id).expect("superclass");
    let from_marker = dispatch_receiver(&ctx, marker_id).expect("interface");
    assert!(dispatch_receiver(&ctx, unrelated_id).is_none());

    assert!(matches!(own.kind(ctx.db), TypeKind::Applied { base, .. } if *base == child_id));
    assert_eq!(from_base, own);
    assert_eq!(from_marker, own);
}

#[test]
fn dispatch_receiver_applies_enclosing_generic_class_to_its_own_type_params() {
    let (mut db, sf) = TestDb::single_kotlin(
        "open class Parent<A>\n\
         class Box<T, U> : Parent<T>() {\n\
             fun inspect() {}\n\
         }\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 1, 0);

    let parent_id = resolve_class(ctx.db, "", "Parent");
    let box_id = resolve_class(ctx.db, "", "Box");

    let on_box = dispatch_receiver(&ctx, box_id).expect("Box dispatch");
    let on_parent = dispatch_receiver(&ctx, parent_id).expect("Parent dispatch");
    assert_eq!(on_box, on_parent);

    let TypeKind::Applied { base, args, .. } = on_box.kind(ctx.db) else {
        panic!("expected applied Box<T, U>");
    };
    assert_eq!(*base, box_id);
    assert_eq!(args.len(), 2);
    assert!(matches!(
        args[0],
        TypeArg::Invariant(t) if matches!(t.kind(ctx.db), TypeKind::TypeParam { owner, index: 0 } if *owner == box_id)
    ));
    assert!(matches!(
        args[1],
        TypeArg::Invariant(t) if matches!(t.kind(ctx.db), TypeKind::TypeParam { owner, index: 1 } if *owner == box_id)
    ));
}

#[test]
fn dispatch_receiver_inner_class_sees_both_inner_and_outer_preferring_innermost() {
    let (mut db, sf) = TestDb::single_kotlin(
        "open class Shared\n\
         class Outer : Shared() {\n\
             inner class Inner : Shared() {\n\
                 fun work() {}\n\
             }\n\
         }\n\
         class Other\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();

    let shared_id = resolve_class(db.db(), "", "Shared");
    let outer_id = resolve_class(db.db(), "", "Outer");
    let inner_id = vlie_declaration_index::declared_nested_type_id(db.db(), outer_id, "Inner")
        .expect("Outer.Inner");
    let other_id = resolve_class(db.db(), "", "Other");

    let work_loc = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        ItemLoc::top_level(1).nested(0),
        0,
    );
    let ctx = context_for_loc(db.db(), sf, work_loc);

    let r_inner = dispatch_receiver(&ctx, inner_id).expect("Inner dispatch");
    let r_outer = dispatch_receiver(&ctx, outer_id).expect("Outer dispatch");
    let r_shared = dispatch_receiver(&ctx, shared_id).expect("Shared dispatch");
    assert!(dispatch_receiver(&ctx, other_id).is_none());

    assert!(matches!(r_inner.kind(ctx.db), TypeKind::Applied { base, .. } if *base == inner_id));
    assert!(matches!(r_outer.kind(ctx.db), TypeKind::Applied { base, .. } if *base == outer_id));
    // Innermost class inheriting Shared wins over Outer.
    assert_eq!(r_shared, r_inner);
}

#[test]
fn dispatch_receiver_non_inner_nested_class_does_not_capture_outer_receiver() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Outer {\n\
             class Nested {\n\
                 fun work() {}\n\
             }\n\
         }\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();

    let outer_id = resolve_class(db.db(), "", "Outer");
    let nested_id = vlie_declaration_index::declared_nested_type_id(db.db(), outer_id, "Nested")
        .expect("Outer.Nested");

    let work_loc = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        ItemLoc::top_level(0).nested(0),
        0,
    );
    let ctx = context_for_loc(db.db(), sf, work_loc);

    let r_nested = dispatch_receiver(&ctx, nested_id).expect("Nested dispatch");
    assert!(matches!(r_nested.kind(ctx.db), TypeKind::Applied { base, .. } if *base == nested_id));
    // `dispatch_receiver` walks `implicit_receiver_candidates` (lexically enclosing classes).
    let r_outer = dispatch_receiver(&ctx, outer_id).expect("Outer lexical owner");
    assert!(matches!(r_outer.kind(ctx.db), TypeKind::Applied { base, .. } if *base == outer_id));
}

#[test]
fn dispatch_receiver_top_level_and_extension_functions_have_no_enclosing_class() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Target\n\
         fun plain() {}\n\
         fun Target.ext() {}\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();

    let target_id = resolve_class(db.db(), "", "Target");
    let plain_ctx = context_for(db.db(), sf, 1, 0);
    let ext_ctx = context_for(db.db(), sf, 2, 0);

    assert!(dispatch_receiver(&plain_ctx, target_id).is_none());
    // Extension receiver is not a class dispatch receiver.
    assert!(dispatch_receiver(&ext_ctx, target_id).is_none());
}

#[test]
fn dispatch_receiver_object_and_companion_object_members() {
    let (mut db, sf) = TestDb::single_kotlin(
        "interface Service\n\
         object Singleton : Service {\n\
             fun run() {}\n\
         }\n\
         class Host {\n\
             companion object : Service {\n\
                 fun make() {}\n\
             }\n\
         }\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();

    let service_id = resolve_class(db.db(), "", "Service");
    let singleton_id = resolve_class(db.db(), "", "Singleton");
    let host_id = resolve_class(db.db(), "", "Host");

    let obj_ctx = context_for(db.db(), sf, 1, 0);
    let r_singleton = dispatch_receiver(&obj_ctx, singleton_id).expect("Singleton");
    assert_eq!(dispatch_receiver(&obj_ctx, service_id), Some(r_singleton));
    assert!(dispatch_receiver(&obj_ctx, host_id).is_none());

    let comp_loc = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        ItemLoc::top_level(2).nested(0),
        0,
    );
    let comp_ctx = context_for_loc(db.db(), sf, comp_loc);
    let comp_id = vlie_declaration_index::companion_type_id_in(comp_ctx.db, comp_ctx.view, host_id)
        .expect("Host.Companion");
    let r_comp = dispatch_receiver(&comp_ctx, comp_id).expect("Companion");
    assert_eq!(dispatch_receiver(&comp_ctx, service_id), Some(r_comp));
    let r_host = dispatch_receiver(&comp_ctx, host_id).expect("Host lexical owner");
    assert!(matches!(r_host.kind(comp_ctx.db), TypeKind::Applied { base, .. } if *base == host_id));
    assert!(dispatch_receiver(&comp_ctx, singleton_id).is_none());
}

#[test]
fn dispatch_receiver_local_class_method_sees_local_supertype_and_enclosing_class() {
    let (mut db, sf) = TestDb::single_kotlin(
        "interface Task\n\
         class Enclosing {\n\
             fun build() {\n\
                 class LocalTask : Task {\n\
                     fun execute() {}\n\
                 }\n\
             }\n\
         }\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();

    let task_id = resolve_class(db.db(), "", "Task");
    let enclosing_id = resolve_class(db.db(), "", "Enclosing");

    let outer_ctx = context_for(db.db(), sf, 1, 0);
    let local_tid = local_class_type_id(db.db(), &outer_ctx.bwsm.body, outer_ctx.func, 0)
        .expect("LocalTask TypeId");
    let local_bodies = inner_class_bodies(db.db(), outer_ctx.func, InnerClass::Local(0));
    let exec_loc = local_bodies
        .into_iter()
        .find(|&loc| !vlie_hir_queries::is_default_constructor(db.db(), loc))
        .expect("LocalTask.execute");
    let local_ctx = context_for_loc(db.db(), sf, exec_loc);

    let r_local = dispatch_receiver(&local_ctx, local_tid).expect("LocalTask");
    let r_task = dispatch_receiver(&local_ctx, task_id).expect("Task");
    let r_enclosing = dispatch_receiver(&local_ctx, enclosing_id).expect("Enclosing");

    assert_eq!(r_local, r_task);
    assert!(
        matches!(r_enclosing.kind(local_ctx.db), TypeKind::Applied { base, .. } if *base == enclosing_id)
    );
}

// ── dispatch_receiver: Java classes, inner vs static nested ────────────────

#[test]
fn dispatch_receiver_java_inner_vs_static_nested_and_inheritance() {
    let (mut db, sf) = TestDb::single_java(
        "interface Iface {}\n\
         class Super {}\n\
         class Outer extends Super {\n\
             class Inner implements Iface {\n\
                 void m() {}\n\
             }\n\
             static class StaticNested {\n\
                 void s() {}\n\
             }\n\
         }\n\
         class Foreign {}\n",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();

    let iface_id = resolve_class(db.db(), "", "Iface");
    let super_id = resolve_class(db.db(), "", "Super");
    let outer_id = resolve_class(db.db(), "", "Outer");
    let inner_id = vlie_declaration_index::declared_nested_type_id(db.db(), outer_id, "Inner")
        .expect("Outer.Inner");
    let static_id =
        vlie_declaration_index::declared_nested_type_id(db.db(), outer_id, "StaticNested")
            .expect("Outer.StaticNested");
    let foreign_id = resolve_class(db.db(), "", "Foreign");

    let inner_loc = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        ItemLoc::top_level(2).nested(0),
        0,
    );
    let inner_ctx = context_for_loc(db.db(), sf, inner_loc);
    let r_inner = dispatch_receiver(&inner_ctx, inner_id).expect("Inner");
    assert_eq!(dispatch_receiver(&inner_ctx, iface_id), Some(r_inner));
    let r_outer = dispatch_receiver(&inner_ctx, outer_id).expect("Outer from Inner");
    assert_eq!(dispatch_receiver(&inner_ctx, super_id), Some(r_outer));
    assert!(dispatch_receiver(&inner_ctx, foreign_id).is_none());

    let static_loc = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        ItemLoc::top_level(2).nested(1),
        0,
    );
    let static_ctx = context_for_loc(db.db(), sf, static_loc);
    assert!(dispatch_receiver(&static_ctx, static_id).is_some());
    assert!(dispatch_receiver(&static_ctx, outer_id).is_some());
    assert!(dispatch_receiver(&static_ctx, super_id).is_some());
    assert!(dispatch_receiver(&static_ctx, foreign_id).is_none());
}
