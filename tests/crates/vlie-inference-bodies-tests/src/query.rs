// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Barrier, mpsc};
use std::time::Duration;

use parking_lot::Mutex;
use salsa::plumbing::AsId as _;
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::file_functions;
use vlie_inference_bodies::{implicit_return, inference, inference_uncached, type_diagnostics};
use vlie_salsa::WellKnownType;
use vlie_test_mocks::TestDb;

#[test]
fn writing_an_input_cancels_running_type_diagnostics() {
    let (entered_tx, entered_rx) = mpsc::sync_channel(1);
    let cancellation = Arc::new(Barrier::new(2));
    let release = Arc::clone(&cancellation);
    let entered = Arc::new(AtomicBool::new(false));
    let active = Arc::clone(&entered);
    let cancellation_signalled = AtomicBool::new(false);
    let mut fixture = TestDb::with_event_hook(move |event| match event.kind {
        salsa::EventKind::WillExecute { database_key }
            if format!("{database_key:?}").starts_with("type_diagnostics(")
                && !active.swap(true, Ordering::AcqRel) =>
        {
            entered_tx.send(()).unwrap();
            release.wait();
        }
        salsa::EventKind::DidSetCancellationFlag
            if active.load(Ordering::Acquire)
                && !cancellation_signalled.swap(true, Ordering::AcqRel) =>
        {
            release.wait();
        }
        _ => {}
    });
    let (file, _) = fixture.add_java("class A { int m() { return 1; } }");
    fixture.seal_workspace();
    let snapshot = fixture.db().clone();
    let worker = std::thread::spawn(move || {
        // The snapshot is discarded as soon as the query returns or unwinds.
        salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
            type_diagnostics(&snapshot, file)
        }))
    });
    entered_rx.recv_timeout(Duration::from_secs(30)).unwrap();
    fixture.set_file_text(file, "class A { int m() { return true; } }");
    assert!(matches!(
        worker.join().unwrap(),
        Err(salsa::Cancelled::PendingWrite)
    ));
    assert_eq!(fixture.db().outstanding_snapshots(), 0);
    let diagnostics = type_diagnostics(fixture.db(), file);
    assert!(
        diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::TypeMismatch)
    );
}

#[test]
fn editing_one_body_preserves_unrelated_type_diagnostics_memo() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let query_log = Arc::clone(&log);
    let mut fixture = TestDb::with_event_hook(move |event| {
        if let salsa::EventKind::WillExecute { database_key } = event.kind
            && format!("{database_key:?}").starts_with("type_diagnostics(")
        {
            query_log.lock().push(database_key.key_index());
        }
    });
    let (changed, _) = fixture.add_java("class A { int m() { return 1; } }");
    let (untouched, _) = fixture.add_java("class B { int m() { return true; } }");
    fixture.seal_workspace();
    assert!(type_diagnostics(fixture.db(), changed).is_empty());
    let old = type_diagnostics(fixture.db(), untouched);
    assert!(old.iter().any(|d| d.kind == DiagnosticKind::TypeMismatch));
    assert_eq!(log.lock().len(), 2);
    log.lock().clear();
    fixture.set_file_text(changed, "class A { int m() { return false; } }");
    assert_eq!(type_diagnostics(fixture.db(), untouched), old);
    assert!(log.lock().is_empty(), "unrelated file query executed");
    assert!(
        type_diagnostics(fixture.db(), changed)
            .iter()
            .any(|d| d.kind == DiagnosticKind::TypeMismatch)
    );
    assert_eq!(log.lock().len(), 1);
}

#[test]
fn unchanged_implicit_return_backdates_callers_and_changed_type_invalidates_them() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let hook = Arc::clone(&log);
    let mut fixture = TestDb::with_event_hook(move |event| {
        if let salsa::EventKind::WillExecute { database_key } = event.kind
            && format!("{database_key:?}").starts_with("implicit_return(")
        {
            hook.lock().push(database_key.key_index());
        }
    });
    let (producer, _) = fixture.add_kotlin("fun value() = 1");
    let (reader, _) = fixture.add_kotlin("fun read() = value()");
    fixture.seal_workspace();
    let read = |fixture: &TestDb| {
        let db = fixture.db();
        let func = file_functions(db, reader)[0];
        let value = implicit_return(db, func);
        assert!(value.is_acyclic());
        let ty = value.ty().unwrap();
        (
            func.as_id(),
            ty.is_bare(db, WellKnownType::KotlinInt),
            ty.is_bare(db, WellKnownType::KotlinBoolean),
        )
    };
    let (reader_key, int, boolean) = read(&fixture);
    assert!(int && !boolean);
    assert!(log.lock().contains(&reader_key));
    let producer_key = file_functions(fixture.db(), producer)[0].as_id();
    assert!(log.lock().contains(&producer_key));
    log.lock().clear();
    fixture.set_file_text(producer, "fun value() = if (true) 1 else 2");
    assert_eq!(read(&fixture), (reader_key, true, false));
    assert!(log.lock().contains(&producer_key));
    assert!(!log.lock().contains(&reader_key));
    log.lock().clear();
    fixture.set_file_text(producer, "fun value() = true");
    assert_eq!(read(&fixture), (reader_key, false, true));
    assert!(log.lock().contains(&producer_key));
    assert!(log.lock().contains(&reader_key));
}

#[test]
fn implicit_return_recovers_after_a_cycle_is_broken() {
    let (mut fixture, file) = TestDb::single_kotlin("fun f() = f()");
    fixture.seal_workspace();
    let db = fixture.db();
    let func = file_functions(db, file)[0];
    let cyclic = implicit_return(db, func);
    assert!(!cyclic.is_acyclic());
    assert!(cyclic.ty().is_none());
    assert!(
        type_diagnostics(db, file)
            .iter()
            .any(|d| d.kind == DiagnosticKind::KRecursionInImplicitTypes)
    );
    fixture.set_file_text(file, "fun f() = 1");
    let db = fixture.db();
    let acyclic = implicit_return(db, file_functions(db, file)[0]);
    assert!(acyclic.is_acyclic());
    assert!(acyclic.ty().unwrap().is_bare(db, WellKnownType::KotlinInt));
    assert!(
        !type_diagnostics(db, file)
            .iter()
            .any(|d| d.kind == DiagnosticKind::KRecursionInImplicitTypes)
    );
}

#[test]
fn uncached_inference_agrees_with_memo_and_is_not_the_memo() {
    let (mut fixture, file) = TestDb::single_java("class A { int m() { return 1; } }");
    fixture.seal_workspace();
    let db = fixture.db();
    let func = file_functions(db, file)[0];
    let cached = inference(db, func);
    let same = inference(db, func);
    assert!(Arc::ptr_eq(&cached, &same));
    let fresh = inference_uncached(db, func);
    assert!(!Arc::ptr_eq(&cached, &fresh));
    assert!(*cached == *fresh);
}

#[test]
fn java_rawness_distinguishes_erased_parameterized_and_non_class_types() {
    use vlie_declaration_index::{ClassViewKey, resolve_type_id_in_view};
    use vlie_inference_bodies::java_class_type_rawness;
    use vlie_item_tree::{Name, PrimitiveType, TypeRef};
    use vlie_type_model::Nullability;

    let (mut fixture, file) = TestDb::single_java("class Box<T> {} class Arg {}");
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, file.file_id(db));
    let imports = vlie_name_resolution::file_import_map(db, file);
    let box_id = resolve_type_id_in_view(db, view, "", "Box").unwrap();
    let named = |name, type_args| TypeRef::Named {
        qualifier: Box::new([]),
        name: Name::new(name),
        type_args,
        qualifier_args: Box::new([]),
        nullable: Nullability::Unknown,
    };
    let raw = named("Box", Box::new([]));
    let parameterized = named("Box", Box::new([named("Arg", Box::new([]))]));
    assert_eq!(
        java_class_type_rawness(db, &imports, &raw, None),
        Some((box_id, true))
    );
    assert_eq!(
        java_class_type_rawness(db, &imports, &parameterized, None),
        Some((box_id, false))
    );
    for unresolved in [
        TypeRef::Primitive(PrimitiveType::Int),
        named("Missing", Box::new([])),
    ] {
        assert_eq!(
            java_class_type_rawness(db, &imports, &unresolved, None),
            None
        );
    }
}

#[test]
fn opted_in_cyclic_body_shares_inference_and_lowering_result() {
    use salsa::Setter as _;
    use vlie_inference_bodies::{body_inference_with_facts, body_lowering_facts};

    let (mut fixture, file) = TestDb::single_kotlin("fun f() = 1");
    fixture.seal_workspace();
    file.set_collect_lowering_facts(fixture.db_mut()).to(true);
    let db = fixture.db();
    let func = file_functions(db, file)[0];
    let both = body_inference_with_facts(db, func);
    assert!(Arc::ptr_eq(&both.result, &inference(db, func)));
    assert!(Arc::ptr_eq(&both.facts, &body_lowering_facts(db, func)));
    assert!(
        both.result
            .expr_types
            .iter()
            .any(|(_, ty)| ty.is_bare(db, WellKnownType::KotlinInt))
    );
}

#[test]
fn inherited_method_closure_reuses_body_only_edits_and_rechecks_signature_edits() {
    use vlie_declaration_index::{ClassViewKey, resolve_type_id_in_view};
    use vlie_inference_bodies::inherited_method_closure;

    let log = Arc::new(Mutex::new(Vec::new()));
    let hook = Arc::clone(&log);
    let mut fixture = TestDb::with_event_hook(move |event| {
        if let salsa::EventKind::WillExecute { database_key } = event.kind
            && format!("{database_key:?}").starts_with("inherited_methods_acyclic(")
        {
            hook.lock().push(database_key.key_index());
        }
    });
    let (parent, _) = fixture.add_java("class Parent { int run(int n) { return n; } }");
    let (_, child) = fixture.add_java("class Child extends Parent {}");
    fixture.seal_workspace();
    let read = |fixture: &TestDb, expected: &str, absent: &str| {
        let db = fixture.db();
        let view = ClassViewKey::of_file(db, child);
        let class = resolve_type_id_in_view(db, view, "", "Child").unwrap();
        let closure = inherited_method_closure(db, view, class);
        assert!(closure.complete);
        assert!(
            closure
                .methods
                .iter()
                .any(|method| method.name.as_str() == expected)
        );
        assert!(
            !closure
                .methods
                .iter()
                .any(|method| method.name.as_str() == absent)
        );
        assert!(Arc::ptr_eq(
            &closure,
            &inherited_method_closure(db, view, class)
        ));
        Arc::as_ptr(&closure).addr()
    };
    let old_address = read(&fixture, "run", "stop");
    assert_eq!(log.lock().len(), 1);
    log.lock().clear();
    fixture.set_file_text(parent, "class Parent { int run(int n) { return n + 1; } }");
    assert_eq!(read(&fixture, "run", "stop"), old_address);
    assert!(log.lock().is_empty());
    fixture.set_file_text(parent, "class Parent { int stop(int n) { return n + 1; } }");
    read(&fixture, "stop", "run");
    assert_eq!(log.lock().len(), 1);
}

#[test]
fn inference_dispatch_selects_acyclic_or_fixpoint_query() {
    for (language, source, cyclic) in [
        (
            vlie_salsa::Language::Java,
            "class A { int m() { return 1; } }",
            false,
        ),
        (
            vlie_salsa::Language::Java,
            "class A { void m() { class Local {} } }",
            true,
        ),
        (
            vlie_salsa::Language::Kotlin,
            "fun m(): Int { return 1 }",
            false,
        ),
        (vlie_salsa::Language::Kotlin, "fun m() = 1", true),
    ] {
        let log = Arc::new(Mutex::new(Vec::new()));
        let hook = Arc::clone(&log);
        let mut fixture = TestDb::with_event_hook(move |event| {
            if let salsa::EventKind::WillExecute { database_key } = event.kind {
                hook.lock().push(format!("{database_key:?}"));
            }
        });
        let (file, _) = fixture.add_file_lang(source, language);
        fixture.seal_workspace();
        let db = fixture.db();
        let function = file_functions(db, file)[0];
        inference(db, function);
        let events = log.lock();
        assert_eq!(
            events
                .iter()
                .any(|name| name.starts_with("inference_cyclic_inner(")),
            cyclic,
            "{source}"
        );
        assert_eq!(
            events
                .iter()
                .any(|name| name.starts_with("inference_acyclic(")),
            !cyclic,
            "{source}"
        );
    }
}

#[test]
fn solved_method_arguments_require_the_selected_parameter_owner() {
    use vlie_declaration_index::{ClassViewKey, resolve_type_id_in_view};
    use vlie_hir_queries::{Expr, function_body};
    use vlie_inference_bodies::solved_method_type_args;
    use vlie_type_model::TypeKind;

    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public class Object {}");
    let (file, _) = fixture.add_java("class Value {} class Use { <T> T id(T t) { return t; } <T> T other(T t) { return t; } Value read(Value v) { return id(v); } }");
    fixture.seal_workspace();
    let db = fixture.db();
    let function = vlie_hir_queries::FunctionLoc::of_member(
        db,
        file.file_id(db),
        vlie_declaration_types::ItemLoc::top_level(1),
        2,
    );
    let view = ClassViewKey::of_file(db, file.file_id(db));
    let owner = resolve_type_id_in_view(db, view, "", "Use").unwrap();
    let value = resolve_type_id_in_view(db, view, "", "Value").unwrap();
    let body = function_body(db, function);
    let call = body
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| {
            matches!(expr, Expr::Call { method_name, .. } if method_name.as_str() == "id")
                .then_some(id)
        })
        .unwrap();
    let result = inference(db, function);
    let args = solved_method_type_args(db, file.file_id(db), &result, call, owner, 0).unwrap();
    assert!(
        matches!(args, [ty] if matches!(ty.kind(db), TypeKind::Applied { base, .. } if *base == value))
    );
    assert!(solved_method_type_args(db, file.file_id(db), &result, call, owner, 1).is_none());
    assert!(solved_method_type_args(db, file.file_id(db), &result, call, owner, 2).is_none());
    assert!(
        solved_method_type_args(
            db,
            file.file_id(db),
            &result,
            body.body.body_expr.unwrap(),
            owner,
            0
        )
        .is_none()
    );
}

#[test]
fn implicit_property_and_member_returns_project_to_the_reading_language() {
    use vlie_declaration_index::ClassViewKey;
    use vlie_declaration_types::ItemLoc;
    use vlie_hir_queries::FunctionLoc;
    use vlie_inference_bodies::{inferred_member_return_type, property_type_from_body};
    use vlie_type_model::{PrimitiveType, Type};

    let mut fixture = TestDb::new();
    let (kotlin, _) = fixture.add_kotlin(
        "class C { fun f() = 1; fun cycle() = cycle() }\nclass P { val p = 1; val q get() = q }",
    );
    let (java, _) = fixture.add_java("class Reader {} ");
    fixture.seal_workspace();
    let db = fixture.db();
    let loc = ItemLoc::top_level(0);
    let kotlin_view = ClassViewKey::of_file(db, kotlin.file_id(db));
    let java_view = ClassViewKey::of_file(db, java.file_id(db));
    let kotlin_result = inferred_member_return_type(db, kotlin_view, kotlin, &loc, 0).unwrap();
    assert!(kotlin_result.is_bare(db, WellKnownType::KotlinInt));
    assert_eq!(
        inferred_member_return_type(db, java_view, kotlin, &loc, 0),
        Some(Type::new_primitive(db, PrimitiveType::Int))
    );
    assert!(inferred_member_return_type(db, kotlin_view, kotlin, &loc, 1).is_none());
    let property = FunctionLoc::of_member(db, kotlin.file_id(db), ItemLoc::top_level(1), 0);
    assert!(
        property_type_from_body(db, property)
            .unwrap()
            .is_bare(db, WellKnownType::KotlinInt)
    );
    let recursive = FunctionLoc::accessor(db, kotlin.file_id(db), ItemLoc::top_level(1), 1, false);
    assert!(property_type_from_body(db, recursive).is_none());
}

#[test]
fn implicit_read_reports_only_a_cycle_reached_by_the_read() {
    use vlie_hir_queries::ImplicitReturnRead;
    use vlie_inference_bodies::implicit_read_reports_cycle;

    let (mut fixture, file) =
        TestDb::single_kotlin("fun leaf() = 1\nfun cycle() = cycle()\nfun reader() {}");
    fixture.seal_workspace();
    let db = fixture.db();
    let funcs = file_functions(db, file);
    for (function, expected) in [(funcs[0], false), (funcs[1], true)] {
        assert_eq!(
            implicit_read_reports_cycle(
                db,
                funcs[2],
                rowan::TextRange::default(),
                ImplicitReturnRead {
                    function,
                    smart_cast: false
                }
            ),
            expected
        );
    }
}

#[test]
fn source_type_nodes_convert_primitive_and_boxed_positions() {
    use vlie_inference_bodies::{type_node_for_java_source, type_node_for_kotlin_source};
    use vlie_type_model::{PrimitiveType, Type};

    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public final class Integer {} ");
    let (file, _) = fixture.add_kotlin("fun use() {} ");
    fixture.seal_workspace();
    let db = fixture.db();
    let java = Type::new_primitive(db, PrimitiveType::Int);
    let kotlin = type_node_for_kotlin_source(db, file.file_id(db), java);
    assert!(kotlin.is_bare(db, WellKnownType::KotlinInt));
    assert_eq!(type_node_for_java_source(db, kotlin, false), java);
    assert!(
        type_node_for_java_source(db, kotlin, true).is_bare(db, WellKnownType::JavaLangInteger)
    );
    let error = Type::new_error(db);
    assert_eq!(
        type_node_for_kotlin_source(db, file.file_id(db), error),
        error
    );
    assert_eq!(type_node_for_java_source(db, error, false), error);
}

#[test]
fn schema_navigation_refuses_plain_members_and_obsolete_column_addresses() {
    use vlie_hir_queries::{BodyOwner, MemberId};
    use vlie_inference_bodies::schema_source_location;
    use vlie_salsa::{DeclOrigin, FqName, SchemaLocation, TypeId};

    let (mut fixture, file) = TestDb::single_kotlin("fun f() = 1");
    fixture.seal_workspace();
    let db = fixture.db();
    let plain = TypeId::new(db, DeclOrigin::Source(file.file_id(db)), FqName::empty());
    assert!(schema_source_location(db, MemberId::new(plain, 0)).is_none());
    let schema = TypeId::new(
        db,
        DeclOrigin::Schema {
            location: SchemaLocation {
                file: file.file_id(db),
                top_level: Some(0),
                nesting: Box::new([]),
                owner: BodyOwner::Member(0),
                inner: Box::new([]),
                call: 0,
            },
            columns: Arc::from(["column".into()]),
        },
        FqName::empty(),
    );
    assert!(schema_source_location(db, MemberId::new(schema, 2)).is_none());
    assert!(schema_source_location(db, MemberId::new(schema, 0)).is_none());
}

#[test]
fn inference_resolution_facts_read_switch_selector_types() {
    use vlie_hir_queries::{Expr, function_body};
    use vlie_inference_bodies::InferredFacts;
    use vlie_name_resolution::ResolutionFacts as _;

    let (mut fixture, file) = TestDb::single_java(
        "class A { void classic(int n) { switch (n) { default: break; } } void enhanced(A a) { switch (a) { default: break; } } }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    for (function, enhanced) in file_functions(db, file).into_iter().zip([false, true]) {
        let body = function_body(db, function);
        let switch = body
            .body
            .exprs
            .iter()
            .find_map(|(id, expr)| matches!(expr, Expr::Match { .. }).then_some(id))
            .unwrap();
        assert_eq!(
            InferredFacts.switch_is_enhanced(db, function, switch),
            enhanced
        );
        assert!(!InferredFacts.switch_is_enhanced(db, function, body.body.body_expr.unwrap()));
    }
}

#[test]
fn body_memo_flush_evicts_acyclic_file_diagnostics_on_the_next_revision() {
    use vlie_core::MemoBudget;
    use vlie_inference_bodies::set_memo_capacity;

    let logs = Arc::new(Mutex::new(None));
    let mut fixture = TestDb::with_logs(Arc::clone(&logs));
    let (first, _) = fixture.add_java("class A { int m() { return 1; } }");
    let (last, _) = fixture.add_java("class B { int m() { return 2; } }");
    let (edited, _) = fixture.add_java("class C {} ");
    fixture.seal_workspace();
    let mut executed_again = |flush: bool| {
        if flush {
            set_memo_capacity(fixture.db_mut(), MemoBudget::Flush);
        }
        type_diagnostics(fixture.db(), first);
        type_diagnostics(fixture.db(), last);
        fixture.set_file_text(
            edited,
            if flush {
                "class C { int y; }"
            } else {
                "class C { int x; }"
            },
        );
        *logs.lock() = Some(Vec::new());
        type_diagnostics(fixture.db(), first);
        logs.lock()
            .take()
            .unwrap()
            .iter()
            .any(|event| event.contains("type_diagnostics("))
    };
    assert!(!executed_again(false));
    assert!(executed_again(true));
}
