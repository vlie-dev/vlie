// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! When the memoized list of a scope's names is used again, and when it is
//! computed again.

use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use parking_lot::Mutex;
use vlie_core::MemoBudget;
use vlie_hir_queries::{FunctionLoc, function_body};
use vlie_name_completion::visible_names::set_memo_capacity;
use vlie_name_resolution::{
    Namespace, enclosing_type_ids, file_import_map, members_over_type_closure,
};
use vlie_salsa::{Db, SourceFile, TestDb, VlieDatabase};

use crate::common::{
    call_site, call_site_in, innermost_block_scope, resolve_name_in_body, spell, visible_names_at,
};

type Logs = Arc<Mutex<Option<Vec<String>>>>;

/// The lists `read` computes, and its answer.
fn computed<T>(logs: &Logs, read: impl FnOnce() -> T) -> (usize, T) {
    *logs.lock() = Some(Vec::new());
    let answer = read();
    let events = logs.lock().take().expect("the list just set");
    let lists = events
        .iter()
        .filter(|event| event.contains("visible_names_in_scope("))
        .count();
    (lists, answer)
}

const SOURCE: &str = "class A { int a; void f(int p) { one(); } void g(int q) { two(); } }";
const OTHER: &str = "class B { void h() { int z = 1; } }";

fn watched(source: &str) -> (Logs, TestDb, [SourceFile; 2]) {
    let logs: Logs = Arc::default();
    let mut db = TestDb::with_logs(Arc::clone(&logs));
    let (sf, _) = db.add_java(source);
    let (other, _) = db.add_java(OTHER);
    db.seal_workspace();
    (logs, db, [sf, other])
}

/// The values listed at the call `marker()`.
fn listed(db: &TestDb, sf: SourceFile, marker: &str) -> Vec<String> {
    let (func, scope) = call_site(db, sf, marker);
    visible_names_at(db.db(), func, scope, Namespace::Value, None)
        .iter()
        .map(|candidate| spell(db.db(), func, candidate))
        .collect()
}

#[test]
fn one_list_serves_every_prefix_of_a_scope() {
    let (logs, db, [sf, _]) = watched(SOURCE);
    let (func, scope) = call_site(&db, sf, "one");
    let typed = |prefix: Option<&str>, ns| {
        visible_names_at(db.db(), func, scope, ns, prefix)
            .iter()
            .map(|candidate| candidate.name.to_string())
            .collect::<Vec<_>>()
    };
    let (lists, names) = computed(&logs, || typed(None, Namespace::Value));
    assert_eq!(
        (lists, names),
        (1, ["p", "a", "f", "g"].map(String::from).to_vec())
    );
    for (prefix, expected) in [("", 4), ("p", 1), ("f", 1), ("fo", 0)] {
        let (lists, names) = computed(&logs, || typed(Some(prefix), Namespace::Value));
        assert_eq!((lists, names.len()), (0, expected), "{prefix:?}");
    }
    let (lists, names) = computed(&logs, || typed(None, Namespace::Type));
    assert_eq!(
        (lists, names),
        (1, ["A", "B"].map(String::from).to_vec()),
        "a namespace"
    );
}

#[test]
fn an_edit_that_changes_no_name_leaves_a_list_uncomputed() {
    for (what, file, text) in [
        (
            "the body of another method",
            0,
            "class A { int a; void f(int p) { one(); } void g(int q) { int z = q; two(); } }",
        ),
        (
            "a comment after the class",
            0,
            "class A { int a; void f(int p) { one(); } void g(int q) { two(); } } // new",
        ),
        (
            "a body of another file",
            1,
            "class B { void h() { int y = 2, x = y; } }",
        ),
    ] {
        let (logs, mut db, files) = watched(SOURCE);
        let before = listed(&db, files[0], "one");
        db.set_file_text(files[file], text);
        assert_eq!(
            computed(&logs, || listed(&db, files[0], "one")),
            (0, before),
            "{what}"
        );
    }
}

#[test]
fn an_edit_of_a_declaration_in_scope_computes_a_list_again() {
    for (what, text, expected) in [
        (
            "a parameter",
            "class A { int a; void f(int r) { one(); } void g(int q) { two(); } }",
            &["local r#0", "A.a", "A.f()", "A.g()"][..],
        ),
        (
            "a local",
            "class A { int a; void f(int p) { int l; one(); } void g(int q) { two(); } }",
            &["local l#0", "local p#0", "A.a", "A.f()", "A.g()"],
        ),
        (
            "a field",
            "class A { int b; void f(int p) { one(); } void g(int q) { two(); } }",
            &["local p#0", "A.b", "A.f()", "A.g()"],
        ),
        (
            "another method's name",
            "class A { int a; void f(int p) { one(); } void h(int q) { two(); } }",
            &["local p#0", "A.a", "A.f()", "A.h()"],
        ),
    ] {
        let (logs, mut db, [sf, _]) = watched(SOURCE);
        assert_eq!(
            listed(&db, sf, "one"),
            ["local p#0", "A.a", "A.f()", "A.g()"],
            "{what}: before"
        );
        db.set_file_text(sf, text);
        let (lists, after) = computed(&logs, || listed(&db, sf, "one"));
        assert_eq!(after, expected, "{what}");
        assert_eq!(lists, 1, "{what}");
    }
}

/// A query that reads the list of the innermost block of a body.
#[salsa::tracked(returns(clone))]
fn reader_of_a_list<'db>(db: &'db dyn Db, func: FunctionLoc<'db>, ns: Namespace) -> Vec<String> {
    let scope = innermost_block_scope(&function_body(db, func));
    visible_names_at(db, func, scope, ns, None)
        .iter()
        .map(|candidate| candidate.name.to_string())
        .collect()
}

/// A list reads the file's import map, so a new import may compute it again.
/// An equal list leaves what reads it uncomputed, which an import of a type
/// always gives for values.
#[test]
fn an_import_of_an_unused_type_leaves_the_readers_of_values_uncomputed() {
    let source = |import: &str| format!("{import}\n{SOURCE}");
    let [without, type_import, value_import] =
        ["", "import p.T;", "import static p.T.c;"].map(source);
    for (case, before, after, ns, computes) in [
        (
            "a type is added",
            &without,
            &type_import,
            Namespace::Value,
            false,
        ),
        (
            "a type is removed",
            &type_import,
            &without,
            Namespace::Value,
            false,
        ),
        (
            "a type is added, for types",
            &without,
            &type_import,
            Namespace::Type,
            true,
        ),
        (
            "a type is removed, for types",
            &type_import,
            &without,
            Namespace::Type,
            true,
        ),
        (
            "a field is added",
            &without,
            &value_import,
            Namespace::Value,
            true,
        ),
        (
            "a field is removed",
            &value_import,
            &without,
            Namespace::Value,
            true,
        ),
    ] {
        let logs: Logs = Arc::default();
        let mut db = TestDb::with_logs(Arc::clone(&logs));
        db.add_java("package p; public class T { public static int c; }");
        let (sf, _) = db.add_java(before);
        db.seal_workspace();
        let read = |db: &TestDb| {
            let (func, _) = call_site(db, sf, "one");
            reader_of_a_list(db.db(), func, ns)
        };
        let first = read(&db);
        db.set_file_text(sf, after);
        *logs.lock() = Some(Vec::new());
        let second = read(&db);
        let events = logs.lock().take().expect("the list just set");
        assert_eq!(
            first != second,
            computes,
            "{case}: {first:?}, then {second:?}"
        );
        assert_eq!(
            events
                .iter()
                .any(|event| event.contains("reader_of_a_list(")),
            computes,
            "{case}"
        );
    }
}

/// What a name, a member and a list answer at `one()` in one database.
fn answers(db: &VlieDatabase, sf: SourceFile) -> Vec<String> {
    let (func, scope) = call_site_in(db, sf, "one");
    let imports = file_import_map(db, sf);
    let body = function_body(db, func);
    let mut answers = Vec::new();
    for name in ["p", "a", "b", "c", "f", "none"] {
        for ns in [Namespace::Value, Namespace::Type] {
            let found = resolve_name_in_body(db, &imports, func, &body, scope, name, ns);
            answers.push(format!("{name} {ns:?}: {found:?}"));
        }
        for class in enclosing_type_ids(db, func) {
            let found = members_over_type_closure(db, class, name, sf.file_id(db));
            answers.push(format!("member {name}: {found:?}"));
        }
    }
    for ns in [Namespace::Value, Namespace::Type, Namespace::Both] {
        let listed = visible_names_at(db, func, scope, ns, None);
        answers.extend(
            listed
                .iter()
                .map(|c| format!("{ns:?}: {}", spell(db, func, c))),
        );
    }
    answers
}

/// Threads that ask one revision at the same time share its memos, and each
/// gets what one thread alone gets. The ids in an answer are the same too,
/// since the clones of a database intern in one table.
#[test]
fn threads_on_one_revision_get_the_same_answers() {
    const THREADS: usize = 4;
    let mut db = TestDb::new();
    db.add_java("package p; public class T { public static int c; }");
    db.add_java("class B { int b; void f() {} }");
    let (sf, _) =
        db.add_java("import static p.T.c; class A extends B { int a; void f(int p) { one(); } }");
    db.seal_workspace();
    for round in 0..8 {
        // A new revision in which no thread has asked yet.
        db.set_file_text(
            sf,
            &format!(
                "import static p.T.c; class A extends B {{ int a; void f(int p) {{ one(); }} \
                 int r{round}; }}"
            ),
        );
        let start = std::sync::Barrier::new(THREADS);
        let found: Vec<Vec<String>> = std::thread::scope(|threads| {
            let workers: Vec<_> = (0..THREADS)
                .map(|_| {
                    let (db, start) = (db.db().clone(), &start);
                    threads.spawn(move || {
                        start.wait();
                        answers(&db, sf)
                    })
                })
                .collect();
            workers
                .into_iter()
                .map(|worker| worker.join().expect("a thread answers"))
                .collect()
        });
        let alone = answers(db.db(), sf);
        for expected in [
            "Value: local p#0",
            "Value: B.b",
            "Value: T.c",
            "Type: type A",
        ] {
            assert!(
                alone.iter().any(|line| line == expected),
                "{expected} in {alone:#?}"
            );
        }
        assert!(
            alone.contains(&format!("Value: A.r{round}")),
            "the revision's own field in {alone:#?}"
        );
        for (thread, found) in found.iter().enumerate() {
            assert_eq!(*found, alone, "round {round}, thread {thread}");
        }
    }
}

/// What decides a pattern's scope or an anonymous class's supertype comes from
/// the caller, so such a scope is listed on each call.
#[test]
fn a_scope_that_needs_the_callers_facts_has_no_memo() {
    for (case, source) in [
        (
            "after a conditional pattern",
            "class A { void f(Object o) { if (!(o instanceof String s)) return; one(); } }",
        ),
        (
            "in an anonymous class",
            "class A { void f(int p) { new B() { void k() { one(); } }; } }",
        ),
    ] {
        let (logs, db, [sf, _]) = watched(source);
        let (lists, first) = computed(&logs, || listed(&db, sf, "one"));
        assert!(!first.is_empty(), "{case}");
        assert_eq!(lists, 0, "{case}");
        assert_eq!(listed(&db, sf, "one"), first, "{case}: again");
        // No type depends on them.
        let (func, scope) = call_site(&db, sf, "one");
        let (lists, _) = computed(&logs, || {
            visible_names_at(db.db(), func, scope, Namespace::Type, None)
        });
        assert_eq!(lists, 1, "{case}: types");
    }
}

#[test]
fn an_evicted_list_computes_to_an_equal_list() {
    let (logs, mut db, [sf, _]) = watched(SOURCE);
    set_memo_capacity(db.db_mut(), MemoBudget::Flush);
    let first = ["one", "two"].map(|marker| listed(&db, sf, marker));
    assert_ne!(first[0], first[1]);
    // Salsa evicts when a revision starts, down to the memo read last.
    salsa::Database::synthetic_write(db.db_mut(), salsa::Durability::LOW);
    let (lists, second) = computed(&logs, || {
        ["one", "two"].map(|marker| listed(&db, sf, marker))
    });
    assert_eq!(second, first);
    assert_eq!(lists, 1, "the capacity keeps one of the two");
}

#[test]
fn a_restored_capacity_keeps_every_list() {
    let (logs, mut db, [sf, _]) = watched(SOURCE);
    set_memo_capacity(db.db_mut(), MemoBudget::Flush);
    set_memo_capacity(
        db.db_mut(),
        MemoBudget::Restore {
            threads: 1,
            scale: 1,
        },
    );
    let first = ["one", "two"].map(|marker| listed(&db, sf, marker));
    salsa::Database::synthetic_write(db.db_mut(), salsa::Durability::LOW);
    assert_eq!(
        computed(&logs, || ["one", "two"]
            .map(|marker| listed(&db, sf, marker))),
        (0, first)
    );
}

/// A cancelled list leaves no memo behind, and the next call lists the same
/// names as a database nothing interrupted, in that revision or the next.
#[test]
fn a_cancelled_list_is_computed_again() {
    cancel_then_list(None);
    cancel_then_list(Some(
        "class A { int b; void f(int r) { one(); } void g(int q) { two(); } }",
    ));
}

fn cancel_then_list(edit: Option<&str>) {
    let expected = {
        let (_, db, [sf, _]) = watched(edit.unwrap_or(SOURCE));
        listed(&db, sf, "one")
    };
    let token: Arc<Mutex<Option<salsa::CancellationToken>>> = Arc::default();
    let cancelled = Arc::new(AtomicBool::new(false));
    let mut db = TestDb::with_event_hook({
        let (token, cancelled) = (Arc::clone(&token), Arc::clone(&cancelled));
        move |event| {
            let starts = matches!(event.kind, salsa::EventKind::WillExecute { .. })
                && format!("{event:?}").contains("visible_names_in_scope(");
            if starts && let Some(token) = token.lock().take() {
                token.cancel();
                cancelled.store(true, Ordering::Relaxed);
            }
        }
    });
    let (sf, _) = db.add_java(SOURCE);
    db.add_java(OTHER);
    db.seal_workspace();
    let (func, scope) = call_site(&db, sf, "one");
    *token.lock() = Some(salsa::Database::cancellation_token(db.db()));
    let first = salsa::Cancelled::catch(AssertUnwindSafe(|| {
        visible_names_at(db.db(), func, scope, Namespace::Value, None)
    }));
    assert!(cancelled.load(Ordering::Relaxed), "the list was started");
    assert!(first.is_err(), "the started list is given up");
    if let Some(text) = edit {
        db.set_file_text(sf, text);
    }
    assert_eq!(listed(&db, sf, "one"), expected, "after {edit:?}");
}
