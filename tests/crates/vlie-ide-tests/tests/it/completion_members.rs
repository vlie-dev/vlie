// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextSize;
use vlie_core::Language;
use vlie_test_mocks::TestDb;

use super::completion_public::{end_of, labels};
use vlie_ide_completion::completion::completion;

/// REQ-8773 in Kotlin: `this.` inside an object expression offers the
/// members the expression declares itself.
#[test]
fn a_kotlin_object_expression_offers_its_own_members() {
    let text = "\
class PoolEntry
fun make() {
    val o = object {
        val prop = 1
        fun own() {}
        fun f() {
            this.
        }
    }
}
";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let found = completion(db.db(), file, end_of(text, "this."));
    let names = labels(&found);
    assert!(
        names.contains(&"own") && names.contains(&"prop") && names.contains(&"f"),
        "object this.: {names:?}"
    );
    assert!(!names.contains(&"PoolEntry"), "object this.: {names:?}");
}

/// REQ-2527 and REQ-8773: a private member of a Kotlin object expression
/// is offered inside the expression only, so `o.` outside it leaves
/// `hidden` out and `this.` inside it offers it.
#[test]
fn a_kotlin_object_expressions_private_member_stays_inside_it() {
    let text = "\
fun make() {
    val o = object {
        private fun hidden() {}
        fun shown() {}
        fun inside() {
            this.
        }
    }
    o.
}
";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();

    let inside = completion(db.db(), file, end_of(text, "this."));
    let names = labels(&inside);
    assert!(
        names.contains(&"hidden") && names.contains(&"shown"),
        "this.: {names:?}"
    );

    let outside = completion(db.db(), file, end_of(text, "o."));
    let names = labels(&outside);
    assert!(names.contains(&"shown"), "o.: {names:?}");
    assert!(!names.contains(&"hidden"), "o.: {names:?}");
}

/// REQ-2527 and REQ-8773: a private member of a Java anonymous class is
/// offered anywhere in the top-level class around it (JLS 6.6.1), and a
/// private member of a Kotlin nested class only inside that class, its
/// companion's inside the class it belongs to too.
#[test]
fn a_private_member_is_offered_where_its_language_reaches_it() {
    let java = "\
class Top {
    void m() {
        new Object() { private int secret; void own() {} }.
    }
}
";
    let mut db = TestDb::new();
    let file = db.add_java(java).0;
    db.seal_workspace();
    let found = completion(db.db(), file, end_of(java, "}."));
    let names = labels(&found);
    assert!(
        names.contains(&"secret") && names.contains(&"own"),
        "java anonymous: {names:?}"
    );

    let kotlin = "\
class Outer {
    class Nested { private val nestedSecret = 1; val nestedOpen = 2 }
    companion object Store { private val companionSecret = 3; val companionOpen = 4 }
    fun f(n: Nested) {
        n.
    }
    fun g(c: Store) {
        c.
    }
}
";
    let mut db = TestDb::new();
    let file = db.add_kotlin(kotlin).0;
    db.seal_workspace();
    let nested = completion(db.db(), file, end_of(kotlin, "n."));
    let names = labels(&nested);
    assert!(names.contains(&"nestedOpen"), "nested: {names:?}");
    assert!(!names.contains(&"nestedSecret"), "nested: {names:?}");

    let companion = completion(db.db(), file, end_of(kotlin, "        c."));
    let names = labels(&companion);
    assert!(names.contains(&"companionSecret"), "companion: {names:?}");
}

/// `kotlin.Any` carries the same root-object penalty as `java.lang.Object`,
/// so its methods rank below inherited superclass members and extensions
/// even when `Any` comes from the modeled Kotlin builtins without a stdlib.
#[test]
fn kotlin_any_members_rank_below_inherited_members_and_extensions() {
    let text = "\
open class Base {
    fun zebra() {}
}
class Child : Base() {
    fun own() {}
}
fun Child.ext() {}
fun use(c: Child) {
    c.
}
";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let found = completion(db.db(), file, end_of(text, "c."));
    let names = labels(&found);
    let pos = |name: &str| {
        names
            .iter()
            .position(|&l| l == name)
            .unwrap_or_else(|| panic!("{name} missing from {names:?}"))
    };
    assert!(pos("own") < pos("zebra"), "{names:?}");
    assert!(pos("zebra") < pos("ext"), "{names:?}");
    for any_member in ["equals", "hashCode", "toString"] {
        assert!(
            pos("ext") < pos(any_member),
            "{any_member} should rank after extensions: {names:?}"
        );
    }
}

/// REQ-8773: the name of a class a Kotlin body declares is no value, so
/// it offers no instance member, as the name of any other class.
#[test]
fn a_kotlin_local_class_name_offers_no_instance_member() {
    let text = "fun f() {\n    class L { fun own() {} }\n    L.\n}\n";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let found = completion(db.db(), file, end_of(text, "L."));
    let names = labels(&found);
    assert!(!names.contains(&"own"), "{names:?}");
}

/// REQ-8773: a parameter that takes any number of arguments is shown as
/// the language declares it, for a method of a class in a body too.
#[test]
fn a_variadic_parameter_is_shown_as_it_is_declared() {
    for (language, text, detail) in [
        (
            Language::Java,
            "class A { void f() { class L { void v(int a, int... b) {} } new L().",
            "(int a, int... b)",
        ),
        (
            Language::Kotlin,
            "fun f() {\n    class L { fun v(a: Int, vararg b: Int) {} }\n    L().",
            "(a: Int, vararg b: Int)",
        ),
        (
            Language::Kotlin,
            "fun Int.v(a: Int, vararg b: Int) {}\nfun f() {\n    1.",
            "(a: Int, vararg b: Int)",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(&format!("{text}\n}} }}\n"), language).0;
        db.seal_workspace();
        let found = completion(db.db(), file, TextSize::of(text));
        let item = found.items.iter().find(|item| item.label == "v");
        let shown = item.and_then(|item| item.detail.as_deref());
        assert_eq!(shown, Some(detail), "{text}");
    }
}
