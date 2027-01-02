// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! When the constants kept for a body and for a field are used again, and
//! when they are computed again.

use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use parking_lot::Mutex;
use vlie_core::{Language, MemoBudget};
use vlie_hir_queries::function_body;
use vlie_name_resolution::constant::{body_constants, kotlin_constant_value};
use vlie_name_resolution::set_memo_capacity;
use vlie_salsa::{SourceFile, TestDb};
use vlie_type_model::constant::Constant as C;

use crate::constant_probe::{const_val, field, local, method, property};

type Logs = Arc<Mutex<Option<Vec<String>>>>;

/// How many times `read` computes the constants of a body, of a field and of
/// a script's property, and what it answers.
fn computed<T>(logs: &Logs, read: impl FnOnce() -> T) -> ([usize; 3], T) {
    *logs.lock() = Some(Vec::new());
    let answer = read();
    let events = logs.lock().take().expect("the list just set");
    let count = |query: &str| events.iter().filter(|event| event.contains(query)).count();
    (
        [
            count("body_constants("),
            count("source_field_constant("),
            count("script_property_constant("),
        ],
        answer,
    )
}

/// A database that logs over `java` and then `kotlin` files.
fn watched(java: &[&str], kotlin: &[&str]) -> (Logs, TestDb, Vec<SourceFile>) {
    let logs: Logs = Arc::default();
    let mut db = TestDb::with_logs(Arc::clone(&logs));
    let mut files: Vec<_> = java.iter().map(|text| db.add_java(text).0).collect();
    files.extend(kotlin.iter().map(|text| db.add_kotlin(text).0));
    db.seal_workspace();
    (logs, db, files)
}

fn read_local(db: &TestDb, class: &str, name: &str) -> Option<C> {
    local(db.db(), method(db.db(), class, "m"), name)
}

const READER: &str =
    "class R { void m() { int a = B.X + 1; int b = 5; } void other() { int c = 7; } }";
const DECLARER: &str = "class B { static final int X = 1 + 1; static final int Y = 9; }";

/// One computation answers for every expression of the body.
#[test]
fn a_body_answers_all_its_expressions_at_once() {
    let (logs, db, _) = watched(&[READER, DECLARER], &[]);
    let func = method(db.db(), "R", "m");
    // The initializer of `X` is a body of its own.
    assert_eq!(
        computed(&logs, || read_local(&db, "R", "a")),
        ([2, 1, 0], Some(C::Int(3)))
    );
    assert_eq!(
        computed(&logs, || read_local(&db, "R", "b")),
        ([0, 0, 0], Some(C::Int(5)))
    );
    assert_eq!(
        computed(&logs, || field(db.db(), "B", "X")),
        ([0, 0, 0], Some(C::Int(2)))
    );
    let (first, second) = (body_constants(db.db(), func), body_constants(db.db(), func));
    assert!(Arc::ptr_eq(&first, &second));
}

#[test]
fn an_edit_that_changes_no_constant_computes_none_again() {
    for (what, file, text) in [
        (
            "the body of another method",
            0,
            "class R { void m() { int a = B.X + 1; int b = 5; } void other() { int c = 8; } }",
        ),
        (
            "a comment before the class",
            0,
            "/* new */ class R { void m() { int a = B.X + 1; int b = 5; } \
             void other() { int c = 7; } }",
        ),
        (
            "a comment in the other file",
            1,
            "// new\nclass B { static final int X = 1 + 1; static final int Y = 9; }",
        ),
        (
            "another constant of the other file",
            1,
            "class B { static final int X = 1 + 1; static final int Y = 10; }",
        ),
    ] {
        let (logs, mut db, files) = watched(&[READER, DECLARER], &[]);
        let before = read_local(&db, "R", "a");
        db.set_file_text(files[file], text);
        assert_eq!(
            computed(&logs, || read_local(&db, "R", "a")),
            ([0, 0, 0], before),
            "{what}"
        );
    }
}

/// An edit computes what reads it again, and no further than the first answer
/// that stays equal.
#[test]
fn an_edit_of_a_constant_reaches_its_readers() {
    for (what, text, counts, expected) in [
        (
            "another value",
            "class B { static final int X = 7; static final int Y = 9; }",
            [2, 1, 0],
            Some(C::Int(8)),
        ),
        (
            "the same value, written otherwise",
            "class B { static final int X = 2; static final int Y = 9; }",
            [1, 1, 0],
            Some(C::Int(3)),
        ),
        (
            "no value",
            "class B { static int X = 1 + 1; static final int Y = 9; }",
            [1, 1, 0],
            None,
        ),
    ] {
        let (logs, mut db, files) = watched(&[READER, DECLARER], &[]);
        assert_eq!(read_local(&db, "R", "a"), Some(C::Int(3)));
        db.set_file_text(files[1], text);
        assert_eq!(
            computed(&logs, || read_local(&db, "R", "a")),
            (counts, expected),
            "{what}"
        );
    }
}

/// An edit can give a name another meaning: the answer follows it.
#[test]
fn an_edit_that_hides_a_constant_changes_the_answer() {
    let (_, mut db, files) = watched(
        &["class R { static final int K = 1; void m() { int a = K; } }"],
        &[],
    );
    for (text, expected) in [
        (
            "class R { static final int K = 1; void m() { int K = 2; int a = K; } }",
            None,
        ),
        (
            "class R { static final int K = 1; void m() { final int K = 2; int a = K; } }",
            Some(C::Int(2)),
        ),
        (
            "class R { static final int K = 3; void m() { int a = K; } }",
            Some(C::Int(3)),
        ),
        ("class R { void m() { int a = K; } }", None),
    ] {
        db.set_file_text(files[0], text);
        assert_eq!(read_local(&db, "R", "a"), expected, "{text}");
    }
}

/// A loop of constants that an edit closes or opens has the answer a new
/// database gives.
#[test]
fn a_loop_that_an_edit_opens_gets_its_values_back() {
    let open = "class A { static final int X = B.X + 1; static final int Y = 1; }";
    let closed = "class A { static final int X = B.X + 1; static final int Y = X; }";
    let (_, mut db, files) = watched(&[open, "class B { static final int X = A.Y; }"], &[]);
    for (text, expected) in [(open, Some(2)), (closed, None), (open, Some(2))] {
        db.set_file_text(files[0], text);
        assert_eq!(field(db.db(), "A", "X"), expected.map(C::Int), "{text}");
        assert_eq!(
            field(db.db(), "B", "X"),
            expected.map(|x| C::Int(x - 1)),
            "{text}"
        );
    }
}

const BUILTINS: &str = "package kotlin\nclass Int\nclass String\n";

/// A `const val` is kept by itself too, and the reader of one in another
/// file isn't computed again for an edit beside it.
#[test]
fn a_kotlin_constant_is_computed_again_only_for_its_own_edits() {
    let reader = "const val A = O.X + 1\n";
    for (what, text, counts, expected) in [
        (
            "nothing",
            "object O { const val X = 1; val y = 1 }\n",
            [0, 0, 0],
            2,
        ),
        (
            "a property beside it",
            "object O { const val X = 1; val y = 2 }\n",
            [0, 0, 0],
            2,
        ),
        (
            "its value",
            "object O { const val X = 5; val y = 1 }\n",
            [0, 2, 0],
            6,
        ),
        (
            "its spelling",
            "object O { const val X = 0x1; val y = 1 }\n",
            [0, 1, 0],
            2,
        ),
    ] {
        let declarer = "object O { const val X = 1; val y = 1 }\n";
        let (logs, mut db, files) = watched(&[], &[BUILTINS, reader, declarer]);
        assert_eq!(const_val(db.db(), files[1], "A"), Some(C::Int(2)));
        db.set_file_text(files[2], text);
        assert_eq!(
            computed(&logs, || const_val(db.db(), files[1], "A")),
            (counts, Some(C::Int(expected))),
            "{what}"
        );
    }
}

/// A file of a Kotlin script, whose constants are its own properties.
fn script_db(db: &mut TestDb, text: &str) -> SourceFile {
    db.add_kotlin(BUILTINS);
    let (script, _) = db.add_file_at("/w/build.kts", text, Language::KotlinScript);
    db.seal_workspace();
    script
}

fn script_value(db: &TestDb, script: SourceFile, name: &str) -> Option<C> {
    let (func, body) = property(db.db(), script, name);
    kotlin_constant_value(db.db(), func, body.body.body_expr?)
}

/// The constants of a script are kept by property, and a loop of them has no
/// value from either end.
#[test]
fn a_script_constant_is_kept_and_follows_its_edits() {
    let logs: Logs = Arc::default();
    let mut db = TestDb::with_logs(Arc::clone(&logs));
    let script = script_db(
        &mut db,
        "const val A = 40\nconst val B = A + 2\nval c = B\nval d = A\nval e = d\n",
    );
    assert_eq!(
        computed(&logs, || script_value(&db, script, "c")),
        ([0, 0, 2], Some(C::Int(42)))
    );
    assert_eq!(
        computed(&logs, || script_value(&db, script, "d")),
        ([0, 0, 0], Some(C::Int(40)))
    );
    assert_eq!(script_value(&db, script, "e"), None, "`d` is not const");
    for (text, c, d) in [
        (
            "const val A = 1\nconst val B = A + 2\nval c = B\nval d = A\n",
            Some(3),
            Some(1),
        ),
        (
            "const val A = B\nconst val B = A + 2\nval c = B\nval d = A\n",
            None,
            None,
        ),
        (
            "fun A() = 1\nconst val B = A + 2\nval c = B\nval d = A\n",
            None,
            None,
        ),
        (
            "const val A = 1\nconst val B: String = A\nval c = B\nval d = A\n",
            None,
            Some(1),
        ),
    ] {
        db.set_file_text(script, text);
        assert_eq!(script_value(&db, script, "c"), c.map(C::Int), "c of {text}");
        assert_eq!(script_value(&db, script, "d"), d.map(C::Int), "d of {text}");
    }
}

/// The constants of a body are given up when others take their place, and
/// come out equal when they are computed again. A field's are kept.
#[test]
fn an_evicted_body_answers_as_before() {
    let budgets = [
        (MemoBudget::Flush, 1),
        (
            MemoBudget::Pool {
                threads: 1,
                scale: 1,
            },
            0,
        ),
    ];
    for (budget, again) in budgets {
        let (logs, mut db, _) = watched(&[READER, DECLARER], &[]);
        set_memo_capacity(db.db_mut(), budget);
        let all = |db: &TestDb| {
            let func = method(db.db(), "R", "m");
            body_constants(db.db(), func)
                .get(crate::constant_probe::initializer(
                    &function_body(db.db(), func).body,
                    "a",
                ))
                .cloned()
        };
        let first = all(&db);
        assert_eq!(first, Some(C::Int(3)));
        // Another body takes the one place a flush leaves.
        local(db.db(), method(db.db(), "R", "other"), "c");
        salsa::Database::synthetic_write(db.db_mut(), salsa::Durability::LOW);
        assert_eq!(
            computed(&logs, || all(&db)),
            ([again, 0, 0], first),
            "{budget:?}"
        );
    }
}

/// A flush lasts until the sizes are restored.
#[test]
fn restored_sizes_keep_bodies_again() {
    let (logs, mut db, _) = watched(&[READER, DECLARER], &[]);
    set_memo_capacity(db.db_mut(), MemoBudget::Flush);
    set_memo_capacity(
        db.db_mut(),
        MemoBudget::Restore {
            threads: 1,
            scale: 1,
        },
    );
    let first = read_local(&db, "R", "a");
    local(db.db(), method(db.db(), "R", "other"), "c");
    salsa::Database::synthetic_write(db.db_mut(), salsa::Durability::LOW);
    assert_eq!(
        computed(&logs, || read_local(&db, "R", "a")),
        ([0, 0, 0], first)
    );
}

/// A cancelled computation leaves no answer behind, and the next one answers
/// as if nothing had interrupted it. Salsa holds a cancellation back while a
/// query that can take part in a cycle runs, so each reader asks for a
/// second constant, where the cancellation then takes hold.
#[test]
fn a_cancelled_computation_runs_again_to_the_right_answer() {
    for query in [
        "body_constants(",
        "source_field_constant(",
        "script_property_constant(",
    ] {
        let token: Arc<Mutex<Option<salsa::CancellationToken>>> = Arc::default();
        let cancelled = Arc::new(AtomicBool::new(false));
        let mut db = TestDb::with_event_hook({
            let (token, cancelled) = (Arc::clone(&token), Arc::clone(&cancelled));
            move |event| {
                let starts = matches!(event.kind, salsa::EventKind::WillExecute { .. })
                    && format!("{event:?}").contains(query);
                if starts && let Some(token) = token.lock().take() {
                    token.cancel();
                    cancelled.store(true, Ordering::Relaxed);
                }
            }
        });
        db.add_java("class R { void m() { int a = B.X + B.Y; } }");
        db.add_java(DECLARER);
        let script = script_db(
            &mut db,
            "const val A = 40\nconst val B = A + 2\nval c = B + A\n",
        );
        let ask = || {
            salsa::attach(db.db(), || {
                (read_local(&db, "R", "a"), script_value(&db, script, "c"))
            })
        };
        *token.lock() = Some(salsa::Database::cancellation_token(db.db()));
        let first = salsa::Cancelled::catch(AssertUnwindSafe(ask));
        assert!(cancelled.load(Ordering::Relaxed), "{query} was started");
        assert!(first.is_err(), "{query} is given up");
        assert_eq!(ask(), (Some(C::Int(11)), Some(C::Int(82))), "{query}");
    }
}
