// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextSize;
use vlie_salsa::{SourceFile, VlieDatabase};
use vlie_test_mocks::TestDb;
use {
    vlie_ide_navigation_targets::navigation_ext::definition, vlie_ide_symbol_queries::Destination,
};

fn at(text: &str, needle: &str, nth: usize) -> TextSize {
    let Some((offset, _)) = text.match_indices(needle).nth(nth) else {
        panic!("missing occurrence {nth} of {needle:?}");
    };
    TextSize::from(offset as u32)
}

#[test]
fn java_failed_overloads_go_to_all_candidates() {
    let text = "class X {} class Y {} class Z {} class A { void f(X x) {} void f(Y y) {} \
                void g(Z o, X x) { f(o); f(null); f(x); this.f(o); this.f(null); } }";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    assert_failed_overloads(db.db(), file, text);
}

#[test]
fn kotlin_failed_overloads_go_to_all_candidates() {
    let text = "class X; class Y; class Z; class A { fun f(x: X?) {} fun f(y: Y?) {} \
                fun g(o: Z, x: X) { f(o); f(null); f(x); this.f(o); this.f(null) } }";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    assert_failed_overloads(db.db(), file, text);
}

fn assert_failed_overloads(db: &VlieDatabase, file: SourceFile, text: &str) {
    for call in [2, 3, 5, 6] {
        let targets = definition(db, file, at(text, "f(", call));
        let mut starts: Vec<_> = targets
            .iter()
            .map(|target| match target {
                Destination::Workspace(t) => t.focus_range.start(),
                Destination::Library(l) => panic!("a library target: {l:?}"),
            })
            .collect();
        starts.sort();
        assert_eq!(
            starts,
            [at(text, "f(", 0), at(text, "f(", 1)],
            "call {call}"
        );
    }
    let targets = definition(db, file, at(text, "f(", 4));
    assert_eq!(targets.len(), 1);
    assert!(matches!(&targets[0], Destination::Workspace(t)
        if t.focus_range.start() == at(text, "f(", 0)));
}

fn assert_targets(
    db: &VlieDatabase,
    file: SourceFile,
    text: &str,
    call: &str,
    declarations: &[&str],
) {
    let targets = definition(db, file, at(text, call, 0));
    let mut starts: Vec<_> = targets
        .iter()
        .map(|target| match target {
            Destination::Workspace(t) => t.focus_range.start(),
            Destination::Library(l) => panic!("a library target: {l:?}"),
        })
        .collect();
    starts.sort();
    let mut expected: Vec<_> = declarations.iter().map(|decl| at(text, decl, 0)).collect();
    expected.sort();
    assert_eq!(starts, expected, "call {call}");
}

#[test]
fn kotlin_named_and_default_member_arguments_select_one_overload() {
    let text = "class X; class Y; class A { fun n(a: X, b: Y) {} fun n() {} \
        fun h(name: String, size: Int = 0) {} fun h(name: String, on: Boolean) {} } \
        fun g(a: A, x: X, y: Y) { a.n(b = y, a = x); a.h(\"a\"); a.h(size = 1, name = \"a\") }";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    for (call, decl) in [
        ("n(b = y", "n(a: X"),
        ("h(\"a\")", "h(name: String, size"),
        ("h(size = 1", "h(name: String, size"),
    ] {
        assert_targets(db.db(), file, text, call, &[decl]);
    }
}

#[test]
fn kotlin_failed_calls_include_member_extension_and_outer_scope_overloads() {
    let text = "class X; class Y; class W; class Z; \
        fun top(w: W) {} fun A.f(w: W) {} fun A.f(w: W, x: X) {} \
        class A { fun f(x: X?) {} fun f(y: Y?) {} fun top(x: X?) {} fun top(y: Y?) {} \
        fun g(a: A, z: Z, w: W) { a.f(z); a.f(null); a.f(w); top(z); top(null); top(w) } }";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    for call in ["f(z)", "f(null)"] {
        assert_targets(
            db.db(),
            file,
            text,
            call,
            &["f(w: W)", "f(w: W,", "f(x: X?", "f(y: Y?"],
        );
    }
    for call in ["top(z)", "top(null)"] {
        assert_targets(
            db.db(),
            file,
            text,
            call,
            &["top(w: W)", "top(x: X?", "top(y: Y?"],
        );
    }
    assert_targets(db.db(), file, text, "f(w)", &["f(w: W)"]);
    assert_targets(db.db(), file, text, "top(w)", &["top(w: W)"]);
}

/// A Kotlin safe call names the callee of the call inside it, so one that
/// selects no overload leads to every candidate too.
#[test]
fn kotlin_failed_safe_calls_go_to_all_candidates() {
    let text = "class X; class Y; class Z; class A { fun f(x: X?) {} fun f(y: Y?) {} } \
        fun g(a: A?, z: Z, x: X) { a?.f(z); a?.f(x) }";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    assert_targets(db.db(), file, text, "f(z)", &["f(x: X?", "f(y: Y?"]);
    assert_targets(db.db(), file, text, "f(x)", &["f(x: X?"]);
}

#[test]
fn java_constructor_overloads_include_creation_and_delegation() {
    let text = "class X {} class Y {} class Z {} class B { B(X x) {} B(Y y) {} B() { this(null); } } \
        class C extends B { C() { super(null); } void g(Z z, X x) { new B(z); new B(null); new B(x); } }";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    for call in ["B(z)", "B(null)", "this(null)", "super(null)"] {
        assert_targets(db.db(), file, text, call, &["B(X x)", "B(Y y)", "B()"]);
    }
    assert_targets(db.db(), file, text, "B(x)", &["B(X x)"]);
}

#[test]
fn java_failed_inherited_overloads_include_both_classes() {
    let text = "class X {} class Y {} class Z {} class B { void f(X x) {} } \
        class A extends B { void f(Y y) {} void g(Z z) { f(z); f(null); } }";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    for call in ["f(z)", "f(null)"] {
        assert_targets(db.db(), file, text, call, &["f(X x)", "f(Y y)"]);
    }
}

#[test]
fn java_diamond_constructor_overloads_go_to_all_candidates() {
    let text = "class X {} class Y {} class Z {} class B<T> { B(X x) {} B(Y y) {} } \
        class A { void g(Z z) { new B<>(z); new B<>(null); } }";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    for call in ["B<>(z)", "B<>(null)"] {
        assert_targets(db.db(), file, text, call, &["B(X x)", "B(Y y)"]);
    }
}

#[test]
fn kotlin_constructor_overloads_go_to_all_candidates() {
    let text = "class X; class Y; class Z; class B { constructor(x: X?) {} constructor(y: Y?) {} } \
        fun g(z: Z) { B(z); B(null) }";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    for call in ["B(z)", "B(null)"] {
        assert_targets(
            db.db(),
            file,
            text,
            call,
            &["constructor(x: X?", "constructor(y: Y?"],
        );
    }
}

#[test]
fn kotlin_failed_calls_include_implicit_receiver_layers() {
    let text = "class X; class Y; class W; class Z; fun f(w: W) {} \
        class B { fun f(x: X?) {} } class A { fun f(y: Y?) {} \
        fun B.g(z: Z) { f(z) } }";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    assert_targets(
        db.db(),
        file,
        text,
        "f(z)",
        &["f(w: W)", "f(x: X?", "f(y: Y?"],
    );
}

#[test]
fn kotlin_failed_constructor_delegations_go_to_all_candidates() {
    let text = "class X; class Y; open class B { constructor(x: X?) {} constructor(y: Y?) {} \
        constructor(): this(null) {} } class C : B { constructor(): super(null) {} }";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    for call in ["this(null)", "super(null)"] {
        assert_targets(
            db.db(),
            file,
            text,
            call,
            &[
                "constructor(x: X?",
                "constructor(y: Y?",
                "constructor(): this",
            ],
        );
    }
}

/// REQ-6401: a superclass call takes an argument under an unstable smart cast
/// by its declared type, so its label goes to the constructor that accepts
/// null, and that of a value that isn't null to the more specific one.
#[test]
fn kotlin_superclass_call_selects_the_constructor_of_the_declared_type() {
    let text = "class Holder(var name: String?)\n\
                open class Base { constructor(value: Any?); constructor(value: String) }\n\
                class Unstable(holder: Holder) : \
                    Base(value = if (holder.name != null) holder.name else \"none\")\n\
                class Known : Base(value = \"known\")";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let db = db.db();
    assert_targets(db, file, text, "value = if", &["value: Any?"]);
    assert_targets(db, file, text, "value = \"known\"", &["value: String"]);
}
