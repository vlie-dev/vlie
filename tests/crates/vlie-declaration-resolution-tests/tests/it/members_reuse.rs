// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! When the memo of a member closure is used again, and when it is computed
//! again.

use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use parking_lot::Mutex;
use vlie_core::MemoBudget;
use vlie_declaration_resolution::{members_over_type_closure, set_memo_capacity};
use vlie_salsa::TestDb;

use crate::member_support::{Sources, java, kotlin};

type Logs = Arc<Mutex<Option<Vec<String>>>>;

/// The closures `read` computes, and its answer.
fn computed<T>(logs: &Logs, read: impl FnOnce() -> T) -> (usize, T) {
    *logs.lock() = Some(Vec::new());
    let answer = read();
    let events = logs.lock().take().expect("the list just set");
    let closures = events
        .iter()
        .filter(|event| event.contains("member_closure("))
        .count();
    (closures, answer)
}

const BASE: &str = "package p; public class Base { public int f(int a) { return 1; } }";
const SUB: &str = "package p; public class Sub extends Base { public int g() { return 2; } }";

fn watched() -> (Logs, Sources) {
    let logs: Logs = Arc::default();
    let sources = Sources::in_db(
        TestDb::with_logs(Arc::clone(&logs)),
        &[java(BASE), java(SUB), kotlin("package p\nfun use() {}")],
    );
    (logs, sources)
}

fn methods(sources: &Sources, name: &str) -> Vec<String> {
    sources.show(members_over_type_closure(
        sources.db(),
        sources.class("p/Sub"),
        name,
        sources.file(1),
    ))
}

#[test]
fn a_second_read_of_a_closure_computes_nothing() {
    let (logs, sources) = watched();
    assert_eq!(
        computed(&logs, || methods(&sources, "f")),
        (1, vec!["p/Base.f(int)".to_owned()])
    );
    assert_eq!(computed(&logs, || methods(&sources, "f")).0, 0, "again");
    assert_eq!(
        computed(&logs, || methods(&sources, "g")).0,
        1,
        "a new name"
    );
}

#[test]
fn an_edit_outside_the_declarations_leaves_a_closure_uncomputed() {
    for (what, file, text) in [
        (
            "the body of the member",
            0,
            "package p; public class Base { public int f(int a) { return 100 + a; } }",
        ),
        (
            "the body of another member",
            1,
            "package p; public class Sub extends Base { public int g() { int z = 9; return z; } }",
        ),
        (
            "a comment after the class",
            0,
            "package p; public class Base { public int f(int a) { return 1; } } // new",
        ),
        (
            "a file the closure doesn't read",
            2,
            "package p\nfun other() {}",
        ),
    ] {
        let (logs, mut sources) = watched();
        let before = methods(&sources, "f");
        let edited = sources.files[file];
        sources.db.set_file_text(edited, text);
        assert_eq!(
            computed(&logs, || methods(&sources, "f")),
            (0, before),
            "{what}"
        );
    }
}

#[test]
fn a_changed_member_or_supertype_computes_a_closure_again() {
    for (what, file, text, expected) in [
        (
            "the parameter of the member",
            0,
            "package p; public class Base { public int f(long a) { return 1; } }",
            &["p/Base.f(long)"][..],
        ),
        (
            "the access of the member",
            0,
            "package p; public class Base { private int f(int a) { return 1; } }",
            &[],
        ),
        (
            "an overload",
            0,
            "package p; public class Base { public int f(int a) { return 1; } void f() {} }",
            &["p/Base.f(int)", "p/Base.f()"],
        ),
        (
            "an override",
            1,
            "package p; public class Sub extends Base { public int f(int b) { return 2; } }",
            &["p/Sub.f(int)"],
        ),
        (
            "the superclass",
            1,
            "package p; public class Sub { public int g() { return 2; } }",
            &[],
        ),
    ] {
        let (logs, mut sources) = watched();
        assert_eq!(methods(&sources, "f"), ["p/Base.f(int)"], "{what}: before");
        let edited = sources.files[file];
        sources.db.set_file_text(edited, text);
        let (closures, after) = computed(&logs, || methods(&sources, "f"));
        assert_eq!(after, expected, "{what}");
        assert_eq!(closures, 1, "{what}");
    }
}

#[test]
fn an_evicted_closure_computes_to_an_equal_answer() {
    let (logs, mut sources) = watched();
    set_memo_capacity(sources.db.db_mut(), MemoBudget::Flush);
    let names = ["f", "g"];
    let first: Vec<_> = names.iter().map(|name| methods(&sources, name)).collect();
    assert_eq!(first, [["p/Base.f(int)"], ["p/Sub.g()"]]);
    // Salsa evicts when a revision starts, down to the memo read last.
    salsa::Database::synthetic_write(sources.db.db_mut(), salsa::Durability::LOW);
    let (closures, second) = computed(&logs, || {
        names
            .iter()
            .map(|name| methods(&sources, name))
            .collect::<Vec<_>>()
    });
    assert_eq!(second, first);
    assert_eq!(closures, 1, "the capacity keeps one of the two");
}

#[test]
fn a_restored_capacity_keeps_every_closure() {
    let (logs, mut sources) = watched();
    set_memo_capacity(sources.db.db_mut(), MemoBudget::Flush);
    set_memo_capacity(
        sources.db.db_mut(),
        MemoBudget::Restore {
            threads: 1,
            scale: 1,
        },
    );
    for name in ["f", "g"] {
        methods(&sources, name);
    }
    salsa::Database::synthetic_write(sources.db.db_mut(), salsa::Durability::LOW);
    let (closures, _) = computed(&logs, || ["f", "g"].map(|name| methods(&sources, name)));
    assert_eq!(closures, 0);
}

/// A cancelled closure leaves no memo behind, and the next call finds the same
/// members as a database nothing interrupted, in that revision or the next.
#[test]
fn a_cancelled_closure_is_computed_again() {
    const EDITED: &str =
        "package p; public class Base { public int f(long a) { return 1; } void f() {} }";
    for (edit, expected) in [
        (None, &["p/Base.f(int)"][..]),
        (Some(EDITED), &["p/Base.f(long)", "p/Base.f()"]),
    ] {
        let token: Arc<Mutex<Option<salsa::CancellationToken>>> = Arc::default();
        let cancelled = Arc::new(AtomicBool::new(false));
        let computed = Arc::new(Mutex::new(0));
        let db = TestDb::with_event_hook({
            let (token, cancelled) = (Arc::clone(&token), Arc::clone(&cancelled));
            let computed = Arc::clone(&computed);
            move |event| {
                let starts = matches!(event.kind, salsa::EventKind::WillExecute { .. })
                    && format!("{event:?}").contains("member_closure(");
                if !starts {
                    return;
                }
                *computed.lock() += 1;
                if let Some(token) = token.lock().take() {
                    token.cancel();
                    cancelled.store(true, Ordering::Relaxed);
                }
            }
        });
        let mut sources = Sources::in_db(db, &[java(BASE), java(SUB)]);
        let (class, file) = (sources.class("p/Sub"), sources.file(1));
        *token.lock() = Some(salsa::Database::cancellation_token(sources.db.db()));
        let first = salsa::Cancelled::catch(AssertUnwindSafe(|| {
            members_over_type_closure(sources.db(), class, "f", file).len()
        }));
        assert!(cancelled.load(Ordering::Relaxed), "the closure was started");
        assert!(first.is_err(), "the started closure is given up");
        if let Some(text) = edit {
            let base = sources.files[0];
            sources.db.set_file_text(base, text);
        }
        assert_eq!(methods(&sources, "f"), expected, "after {edit:?}");
        assert_eq!(*computed.lock(), 2, "the cancelled one left no memo");
    }
}
