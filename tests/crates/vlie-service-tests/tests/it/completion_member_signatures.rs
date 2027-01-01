// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextSize;
use vlie_salsa::TestDb;

use super::completion_public::labels;
use vlie_ide_completion::completion::{CompletionItem, Completions, completion};

#[test]
fn unresolved_kotlin_override_matches_java_platform_parameter() {
    let mut db = TestDb::new();
    db.add_java("package p; public class Base<E> { public void put(String s) {} }");
    let text = "import p.Base\nclass Sub : Base<Int>() { override fun put(s: String) {} fun f() { this. } }";
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let offset = TextSize::from((text.find("this.").unwrap() + 5) as u32);
    let found = completion(db.db(), file, offset);
    assert_eq!(named(&found, "put").len(), 1, "{:?}", labels(&found));
}

/// The items of `found` labeled `label`.
fn named<'a>(found: &'a Completions, label: &str) -> Vec<&'a CompletionItem> {
    found.items.iter().filter(|i| i.label == label).collect()
}

/// The details of the items of `found` labeled `label`, sorted.
fn details(found: &Completions, label: &str) -> Vec<String> {
    let mut details: Vec<String> = named(found, label)
        .iter()
        .filter_map(|i| i.detail.clone())
        .collect();
    details.sort();
    details
}

/// The completions after the `this.` that follows `anchor` in `text`.
fn after_this(
    db: &TestDb,
    file: vlie_salsa::SourceFile,
    text: &str,
    anchor: &str,
) -> Completions {
    let base = text.find(anchor).unwrap();
    let dot = base + text[base..].find("this.").unwrap() + "this.".len();
    completion(db.db(), file, TextSize::from(dot as u32))
}

/// REQ-8773: `this.` offers each overload of a name, told apart by
/// parameter types, and an override once, in a declared, a local and an
/// anonymous class.
#[test]
fn overloads_differ_by_parameter_types_and_an_override_appears_once() {
    let text = "\
interface Source<T> { void accept(T item); }
class Base {
    void put(int a) {}
    void same(int a) {}
}
class Sub extends Base implements Source<String> {
    void put(long a) {}
    @Override void same(int a) {}
    public void accept(String item) {}
    void declared() {
        this.
    }
    void inner() {
        class Local {
            void put(int a) {}
            void put(long a) {}
            void same(int a) {}
            void inLocal() {
                this.
            }
        }
        Base anonymous = new Base() {
            void put(long a) {}
            void same(int a) {}
            void inAnonymous() {
                this.
            }
        };
    }
}
";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();

    let declared = after_this(&db, file, text, "void declared()");
    assert_eq!(
        details(&declared, "put"),
        ["(int a)", "(long a)"],
        "declared put: {:?}",
        labels(&declared)
    );
    assert_eq!(named(&declared, "same").len(), 1, "declared same");
    assert_eq!(named(&declared, "accept").len(), 1, "declared accept");

    let local = after_this(&db, file, text, "void inLocal()");
    assert_eq!(
        details(&local, "put"),
        ["(int a)", "(long a)"],
        "local put: {:?}",
        labels(&local)
    );
    assert_eq!(named(&local, "same").len(), 1, "local same");

    let anonymous = after_this(&db, file, text, "void inAnonymous()");
    assert_eq!(
        details(&anonymous, "put"),
        ["(int a)", "(long a)"],
        "anonymous put: {:?}",
        labels(&anonymous)
    );
    assert_eq!(named(&anonymous, "same").len(), 1, "anonymous same");
}

/// REQ-8773: a type variable parameter stands for the argument the
/// subclass gives it, so `put(T)` inherited by `B<S, N> extends A<S>` is
/// `put(S)`, another overload than `B`'s own `put(N)`, while `C<S>
/// extends A<S>`'s `put(S)` overrides it and appears once.
#[test]
fn an_inherited_type_variable_parameter_is_compared_after_substitution() {
    let text = "\
class A<T> { void put(T t) {} }
class B<S, N> extends A<S> {
    void put(N n) {}
    void inB() {
        this.
    }
}
class C<S> extends A<S> {
    void put(S s) {}
    void inC() {
        this.
    }
}
";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();

    let overload = after_this(&db, file, text, "void inB()");
    assert_eq!(
        details(&overload, "put"),
        ["(N n)", "(T t)"],
        "B put: {:?}",
        labels(&overload)
    );
    let overriding = after_this(&db, file, text, "void inC()");
    assert_eq!(
        details(&overriding, "put"),
        ["(S s)"],
        "C put: {:?}",
        labels(&overriding)
    );
}
