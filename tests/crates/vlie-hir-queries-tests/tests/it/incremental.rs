// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::query_log::QueryLog;
use std::panic::AssertUnwindSafe;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use vlie_core::{Language, MemoBudget};
use vlie_hir_queries::{
    FunctionLoc, body_base_offset, body_sites, decl_name_ranges, file_functions, function_body,
};
use vlie_salsa::{CallCancellation, Db, SourceFile, TestDb};

fn named_function<'db>(db: &'db dyn Db, file: SourceFile, name: &str) -> FunctionLoc<'db> {
    let tree = vlie_item_tree::queries::item_tree(db, file);
    file_functions(db, file)
        .into_iter()
        .find(|func| {
            func.function_item(db, tree)
                .is_some_and(|item| item.name.as_str() == name)
        })
        .expect("named function")
}

fn java_method<'db>(db: &'db dyn Db, file: SourceFile, index: u32) -> FunctionLoc<'db> {
    FunctionLoc::of_member(
        db,
        file.file_id(db),
        vlie_hir_queries::ItemLoc::top_level(0),
        index,
    )
}

// A consumer of each projection models Salsa's validation of a later
// semantic stage without starting any semantic stage or exposing internals.
#[salsa::tracked(returns(copy))]
fn body_reader<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> usize {
    function_body(db, func).body.exprs.len()
}

#[salsa::tracked(returns(copy))]
fn sites_reader<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> bool {
    body_sites(db, func).local_class_scope_in_body(0).is_some()
}

#[test]
fn edits_in_an_earlier_body_backdate_the_later_body_and_sites() {
    fn assert_current_sites(db: &dyn Db, func: FunctionLoc<'_>, source: &str) {
        let base = body_base_offset(db, func);
        let sites = body_sites(db, func);
        let local = sites
            .local_class_scope_in_body(0)
            .expect("local class site");
        let declared = local.declared + base;
        let written = &source[usize::from(declared.start())..usize::from(declared.end())];
        assert!(written.trim_start().starts_with("class Local"), "{written}");
        let body = function_body(db, func);
        let literal = body
            .body
            .exprs
            .iter()
            .find_map(|(id, expr)| {
                matches!(
                    expr,
                    vlie_hir_queries::Expr::Literal(vlie_hir_queries::Literal {
                        kind: vlie_hir_queries::LiteralKind::Int(2),
                    })
                )
                .then_some(id)
            })
            .expect("written return value");
        let range = body.source_map.expr_range_at(literal, base);
        assert_eq!(
            source[usize::from(range.start())..usize::from(range.end())].trim(),
            "2"
        );
    }

    for (language, before, after) in [
        (
            Language::Java,
            "class C { int first() { return 1; } int second() { class Local {} return 2; } }",
            "class C { int first() { int x = 10; return x + 1; } int second() { class Local {} return 2; } }",
        ),
        (
            Language::Kotlin,
            "fun first() { val a = 1 }\nfun second(): Int { class Local; return 2 }",
            "fun first() { val a = 1; val b = a + 1 }\nfun second(): Int { class Local; return 2 }",
        ),
    ] {
        let log = QueryLog::default();
        let mut fixture = log.database();
        let (file, _) = fixture.add_file_lang(before, language);
        fixture.seal_workspace();
        log.start();
        let (first_count, second_count, second_base) = {
            let db = fixture.db();
            let first = named_function(db, file, "first");
            let second = named_function(db, file, "second");
            let second_count = body_reader(db, second);
            assert!(sites_reader(db, second));
            assert_current_sites(db, second, before);
            (
                body_reader(db, first),
                second_count,
                body_base_offset(db, second),
            )
        };
        assert_eq!(log.executions("body_reader"), 2);
        assert_eq!(log.executions("sites_reader"), 1);
        fixture.set_file_text(file, after);
        log.start();
        let db = fixture.db();
        let second = named_function(db, file, "second");
        assert_eq!(body_reader(db, second), second_count);
        assert!(sites_reader(db, second));
        assert!(body_base_offset(db, second) > second_base);
        assert_current_sites(db, second, after);
        assert_eq!(log.executions("body_reader"), 0);
        assert_eq!(log.executions("sites_reader"), 0);

        let first = named_function(db, file, "first");
        assert!(body_reader(db, first) > first_count);
        assert_eq!(log.executions("body_reader"), 1);
    }
}

#[test]
fn editing_another_file_does_not_execute_unchanged_body_queries() {
    let log = QueryLog::default();
    let mut fixture = log.database();
    let (other, _) = fixture.add_file_at("Other.java", "class Other {}", Language::Java);
    let (file, _) = fixture.add_file_at(
        "C.java",
        "class C { int f() { return 2; } }",
        Language::Java,
    );
    fixture.seal_workspace();
    {
        let db = fixture.db();
        let func = named_function(db, file, "f");
        let _ = function_body(db, func);
        let _ = body_sites(db, func);
    }
    fixture.set_file_text(other, "class Other { int n; }");
    log.start();
    let db = fixture.db();
    let func = named_function(db, file, "f");
    let _ = function_body(db, func);
    let _ = body_sites(db, func);
    assert_eq!(log.executions("function_body"), 0);
    assert_eq!(log.executions("body_sites"), 0);
}

#[test]
fn evicted_bodies_and_sites_recompute_equal_results() {
    let source = "class C { int first() { return Math.abs(-2); } int second() { return 3; } }";
    for flush in [false, true] {
        let log = QueryLog::default();
        let mut fixture = log.database();
        let (file, _) = fixture.add_file_at("C.java", source, Language::Java);
        let (edited, _) = fixture.add_file_at("Other.java", "class Other {}", Language::Java);
        fixture.seal_workspace();
        let (mut reference, reference_file) = TestDb::single_java(source);
        reference.seal_workspace();

        if flush {
            vlie_hir_queries::set_memo_capacity(fixture.db_mut(), MemoBudget::Flush);
        }
        {
            let db = fixture.db();
            let first = java_method(db, file, 0);
            let second = java_method(db, file, 1);
            let reference_db = reference.db();
            let reference_func = java_method(reference_db, reference_file, 0);
            assert!(
                function_body(db, first).as_ref()
                    == function_body(reference_db, reference_func).as_ref()
            );
            assert_eq!(
                body_sites(db, first).as_ref(),
                body_sites(reference_db, reference_func).as_ref()
            );
            let _ = function_body(db, second);
            let _ = body_sites(db, second);
        }
        fixture.set_file_text(edited, "class Other { int x; }");
        log.start();
        let db = fixture.db();
        let first = java_method(db, file, 0);
        let reference_db = reference.db();
        let reference_func = java_method(reference_db, reference_file, 0);
        assert!(
            function_body(db, first).as_ref()
                == function_body(reference_db, reference_func).as_ref()
        );
        assert_eq!(
            body_sites(db, first).as_ref(),
            body_sites(reference_db, reference_func).as_ref()
        );
        assert_eq!(log.executions("function_body"), usize::from(flush));
        assert_eq!(log.executions("body_sites"), usize::from(flush));
    }
}

#[test]
fn cancellation_during_body_query_can_be_retried() {
    let call = Arc::new(CallCancellation::default());
    let armed = Arc::new(AtomicBool::new(false));
    let mut fixture = TestDb::with_event_hook({
        let call = Arc::clone(&call);
        let armed = Arc::clone(&armed);
        move |event| {
            if matches!(event.kind, salsa::EventKind::WillExecute { .. })
                && format!("{:?}", event.kind).contains("function_body(")
                && armed.swap(false, Ordering::AcqRel)
            {
                call.cancel();
            }
        }
    });
    let (file, _) = fixture.add_java("class C { int f() { return 1; } }");
    fixture.seal_workspace();
    let _ = named_function(fixture.db(), file, "f");
    // Discovering all functions may lower the body, so invalidate the body
    // before arming the hook and resolve its interned address directly.
    fixture.set_file_text(file, "class C { int f() { return 12; } }");
    fixture.db_mut().set_call(Some(Arc::clone(&call)));
    armed.store(true, Ordering::Release);
    let result = salsa::Cancelled::catch(AssertUnwindSafe(|| {
        let db = fixture.db();
        let func = java_method(db, file, 0);
        let _ = function_body(db, func);
    }));
    assert!(matches!(result, Err(salsa::Cancelled::Local)));
    assert!(!armed.load(Ordering::Acquire));
    assert!(call.finish());
    fixture.db_mut().set_call(None);
    let db = fixture.db();
    let func = named_function(db, file, "f");
    let body = function_body(db, func);
    assert!(body.body.exprs.iter().any(|(_, expr)| matches!(
        expr,
        vlie_hir_queries::Expr::Literal(vlie_hir_queries::Literal {
            kind: vlie_hir_queries::LiteralKind::Int(12)
        })
    )));
}

#[test]
fn declaration_name_ranges_follow_shifted_declarations() {
    let (mut fixture, file) = TestDb::single_java("class C { int f() { return 1; } int x; }");
    fixture.seal_workspace();
    let before = decl_name_ranges(fixture.db(), file);
    fixture.set_file_text(file, "   class C { int f() { return 1; } int x; }");
    let after = decl_name_ranges(fixture.db(), file);
    assert_eq!(before.len(), after.len());
    assert_eq!(before.len(), 3);
    for (previous, shifted) in before.iter().zip(after.iter()) {
        assert_eq!(*shifted, *previous + rowan::TextSize::from(3));
    }
}
