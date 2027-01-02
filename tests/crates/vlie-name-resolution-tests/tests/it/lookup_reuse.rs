// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! When the answers kept for the names of a scope are used again, and when
//! they are computed again.

use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use parking_lot::Mutex;
use vlie_core::MemoBudget;
use vlie_name_resolution::{Namespace, WrittenFacts, resolve_name_in_body, set_memo_capacity};
use vlie_salsa::{SourceFile, TestDb};

use crate::lookup_common::{Ask, Place, TYPE, VALUE};

type Logs = Arc<Mutex<Option<Vec<String>>>>;

/// How many times `read` computes the answers of a scope and the uses of a
/// body, and what it answers.
fn computed<T>(logs: &Logs, read: impl FnOnce() -> T) -> ([usize; 2], T) {
    *logs.lock() = Some(Vec::new());
    let answer = read();
    let events = logs.lock().take().expect("the list just set");
    let count = |query: &str| events.iter().filter(|event| event.contains(query)).count();
    ([count("scope_answers("), count("body_uses(")], answer)
}

const SOURCE: &str = "class A { int a = 0; void f(int p) { one(a, p); { int a; inner(a); } } \
     void g(int q) { two(a, q); } }";
const OTHER: &str = "class B { void h() { int z = 1; } }";

fn watched() -> (Logs, TestDb, [SourceFile; 2]) {
    let logs: Logs = Arc::default();
    let mut db = TestDb::with_logs(Arc::clone(&logs));
    let (sf, _) = db.add_java(SOURCE);
    let (other, _) = db.add_java(OTHER);
    db.seal_workspace();
    (logs, db, [sf, other])
}

fn named(db: &TestDb, sf: SourceFile, marker: &str, name: &str) -> Vec<String> {
    Place::of_call(db, sf, marker).names(name, VALUE)
}

#[test]
fn a_scope_answers_all_its_names_at_once() {
    let (logs, db, [sf, _]) = watched();
    let place = Place::of_call(&db, sf, "one");
    let inner = Place::of_call(&db, sf, "inner");
    for (case, place, name, ask, counts, expected) in [
        ("the first name", &place, "a", VALUE, [1, 1], &["A.a"][..]),
        (
            "a second name of the scope",
            &place,
            "p",
            VALUE,
            [0, 0],
            &["local p#0"],
        ),
        ("the first again", &place, "a", VALUE, [0, 0], &["A.a"]),
        (
            "another way of asking",
            &place,
            "one",
            Ask::Callee,
            [1, 0],
            &[],
        ),
        ("another namespace", &place, "a", TYPE, [1, 0], &[]),
        (
            "another scope of the body",
            &inner,
            "a",
            VALUE,
            [1, 0],
            &["local a#0"],
        ),
        // Asked for one by one, and kept by nobody.
        (
            "a name the scope doesn't use",
            &place,
            "q",
            VALUE,
            [0, 0],
            &[],
        ),
        (
            "a member the scope doesn't use",
            &place,
            "f",
            Ask::Callee,
            [0, 0],
            &["A.f()"],
        ),
    ] {
        let (found, names) = computed(&logs, || place.names(name, ask));
        assert_eq!(names, expected, "{case}");
        assert_eq!(found, counts, "{case}");
    }
}

/// A lookup with a body or an import map of the caller's own, or with the
/// caller's own filter, neither reads nor writes what the tracked ones answer.
#[test]
fn a_lookup_of_the_callers_own_body_keeps_nothing() {
    let (logs, db, [sf, _]) = watched();
    let place = Place::of_call(&db, sf, "one");
    let own_body = (*place.body).clone();
    let own_imports = vlie_name_resolution::import_map::import_map_with(db.db(), sf, &[]);
    for (case, body, imports) in [
        ("a body", &own_body, &*place.imports),
        ("an import map", &*place.body, &own_imports),
    ] {
        let (found, names) = computed(&logs, || {
            resolve_name_in_body(
                db.db(),
                imports,
                place.func,
                body,
                place.scope,
                "a",
                Namespace::Value,
                &WrittenFacts,
            )
        });
        assert_eq!(place.spelled(&names), ["A.a"], "{case}");
        assert_eq!(found, [0, 0], "{case}");
    }
    let (found, names) = computed(&logs, || {
        vlie_name_resolution::resolve_matching_value_in_body(
            db.db(),
            &place.site(),
            "a",
            &WrittenFacts,
            &|_| true,
        )
    });
    assert_eq!(place.spelled(&names), ["A.a"], "a filter");
    assert_eq!(found, [0, 0], "a filter");
}

#[test]
fn an_edit_outside_a_body_leaves_its_answers_uncomputed() {
    for (what, file, text) in [
        (
            "the body of another method",
            0,
            "class A { int a = 0; void f(int p) { one(a, p); { int a; inner(a); } } \
             void g(int q) { int z = q; two(a, z); } }",
        ),
        (
            "a comment after the class",
            0,
            "class A { int a = 0; void f(int p) { one(a, p); { int a; inner(a); } } \
             void g(int q) { two(a, q); } } // new",
        ),
        (
            "a body of another file",
            1,
            "class B { void h() { int y = 2, x = y; } }",
        ),
    ] {
        let (logs, mut db, files) = watched();
        let before = named(&db, files[0], "one", "a");
        db.set_file_text(files[file], text);
        assert_eq!(
            computed(&logs, || named(&db, files[0], "one", "a")),
            ([0, 0], before),
            "{what}"
        );
    }
}

#[test]
fn an_edit_of_what_a_name_means_computes_its_scope_again() {
    for (what, counts, text, expected) in [
        (
            "a local in the scope",
            [1, 1],
            "class A { int a; void f(int p) { int a; one(a, p); } void g(int q) {} }",
            &["local a#0"][..],
        ),
        (
            "a field no longer there",
            [1, 0],
            "class A { int b; void f(int p) { one(a, p); { int a; inner(a); } } \
             void g(int q) { two(a, q); } }",
            &[],
        ),
        (
            "the field's initializer, which its name doesn't read",
            [0, 0],
            "class A { int a = 7 + 1; void f(int p) { one(a, p); { int a; inner(a); } } \
             void g(int q) { two(a, q); } }",
            &["A.a"],
        ),
    ] {
        let (logs, mut db, [sf, _]) = watched();
        assert_eq!(named(&db, sf, "one", "a"), ["A.a"], "{what}: before");
        db.set_file_text(sf, text);
        let (found, after) = computed(&logs, || named(&db, sf, "one", "a"));
        assert_eq!(after, expected, "{what}");
        assert_eq!(found, counts, "{what}");
    }
}

/// The answers of a scope read the file's import map, so a new import computes
/// them again. The uses of the body don't, and an import the scope has no use
/// for leaves every answer as it was.
#[test]
fn an_import_computes_the_answers_again_and_not_the_uses() {
    let source =
        |import: &str| format!("package k; {import} class A {{ void f(int p) {{ one(T, p); }} }}");
    for (case, before, after, types) in [
        (
            "an unused type is added",
            "",
            "import p.U;",
            ["type k.T", "type k.T"],
        ),
        (
            "an unused type is removed",
            "import p.U;",
            "",
            ["type k.T", "type k.T"],
        ),
        (
            "a type of the name is added",
            "",
            "import p.T;",
            ["type k.T", "type p.T"],
        ),
        (
            "a type of the name is removed",
            "import p.T;",
            "",
            ["type p.T", "type k.T"],
        ),
    ] {
        let logs: Logs = Arc::default();
        let mut db = TestDb::with_logs(Arc::clone(&logs));
        for text in [
            "package p; public class T {}",
            "package p; public class U {}",
        ] {
            db.add_java(text);
        }
        db.add_java("package k; class T {}");
        let (sf, _) = db.add_java(&source(before));
        db.seal_workspace();
        let ask = |db: &TestDb| {
            let place = Place::of_call(db, sf, "one");
            [place.names("T", TYPE), place.names("p", VALUE)]
        };
        assert_eq!(ask(&db), [[types[0]], ["local p#0"]], "{case}: before");
        db.set_file_text(sf, &source(after));
        let ([scopes, bodies], found) = computed(&logs, || ask(&db));
        assert_eq!(found, [[types[1]], ["local p#0"]], "{case}");
        assert!(
            scopes <= 2,
            "{case}: one computation for each namespace at most"
        );
        assert_eq!(bodies, 0, "{case}: the uses of the body");
    }
}

/// Salsa evicts when a revision starts, down to the memo read last, so of two
/// bodies one is computed again and both answer as before. Each scope uses one
/// name, whose member closure is evicted and kept with the scope.
#[test]
fn evicted_answers_and_uses_compute_to_equal_ones() {
    let logs: Logs = Arc::default();
    let mut db = TestDb::with_logs(Arc::clone(&logs));
    let (sf, _) = db.add_java(
        "class A { void one() {} void two() {} void f() { one(); } void g() { two(); } }",
    );
    db.seal_workspace();
    set_memo_capacity(db.db_mut(), MemoBudget::Flush);
    let ask = |db: &TestDb| {
        ["one", "two"].map(|marker| Place::of_call(db, sf, marker).names(marker, Ask::Callee))
    };
    let first = ask(&db);
    assert_eq!(first, [["A.one()"], ["A.two()"]]);
    salsa::Database::synthetic_write(db.db_mut(), salsa::Durability::LOW);
    let (counts, second) = computed(&logs, || ask(&db));
    assert_eq!(second, first);
    assert_eq!(counts, [1, 1], "the capacity keeps one scope and one body");
    let (counts, third) = computed(&logs, || ask(&db));
    assert_eq!((counts, third), ([0, 0], first), "in the same revision");
}

#[test]
fn a_restored_capacity_keeps_every_scope() {
    let (logs, mut db, [sf, _]) = watched();
    set_memo_capacity(db.db_mut(), MemoBudget::Flush);
    set_memo_capacity(
        db.db_mut(),
        MemoBudget::Restore {
            threads: 1,
            scale: 1,
        },
    );
    let ask = |db: &TestDb| ["one", "two"].map(|marker| named(db, sf, marker, "a"));
    let first = ask(&db);
    salsa::Database::synthetic_write(db.db_mut(), salsa::Durability::LOW);
    assert_eq!(computed(&logs, || ask(&db)), ([0, 0], first));
}

/// A cancelled computation leaves no answer behind, and the next one answers
/// as if nothing had interrupted it, in that revision or the next.
#[test]
fn a_cancelled_scope_is_computed_again() {
    for (query, later) in [
        ("scope_answers(", false),
        ("body_uses(", false),
        ("scope_answers(", true),
        ("body_uses(", true),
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
        let (sf, _) = db.add_java(SOURCE);
        db.seal_workspace();
        let place = Place::of_call(&db, sf, "one");
        *token.lock() = Some(salsa::Database::cancellation_token(db.db()));
        let first = salsa::Cancelled::catch(AssertUnwindSafe(|| place.resolve("a", VALUE)));
        assert!(cancelled.load(Ordering::Relaxed), "{query} was started");
        assert!(first.is_err(), "{query} is given up");
        drop(place);
        if later {
            db.set_file_text(sf, "class A { int a; void f(int r) { int p; one(a, p); } }");
        }
        let place = Place::of_call(&db, sf, "one");
        for (name, expected) in [("a", "A.a"), ("p", "local p#0"), ("r", "local r#0")] {
            let expected: &[&str] = if name == "r" && !later {
                &[]
            } else {
                &[expected]
            };
            assert_eq!(
                place.names(name, VALUE),
                expected,
                "{query}, later {later}: {name}"
            );
        }
    }
}
