// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which type the syntax around the cursor expects, seen in how the list
//! ranks locals of that type (SPC-0300).

use vlie_salsa::TestDb;

use super::ranking::LIMIT;
use super::tests::{end_of, labels};
use super::*;

/// The first candidate after `needle` in `text`.
fn first(language: Language, text: &str, needle: &str) -> String {
    let mut db = TestDb::new();
    let file = db.add_file_lang(text, language).0;
    db.seal_workspace();
    let found = completion(db.db(), file, end_of(text, needle));
    labels(&found)
        .first()
        .unwrap_or_else(|| panic!("nothing after {needle:?} in {text}"))
        .to_string()
}

/// Asserts that after each `statement`, whose `|` is the cursor, the local
/// it names ranks first: `va` is an `int`, `vb` a `boolean` and `vc` a
/// `String`.
fn assert_first(language: Language, cases: &[(&str, &str)]) {
    let locals = if language == Language::Java {
        "int va = 0; boolean vb = true; String vc = null;"
    } else {
        "val va: Int = 0; val vb: Boolean = true; val vc: String = \"\""
    };
    for (statement, expected) in cases {
        let (before, after) = statement.split_once('|').unwrap();
        let method = if language == Language::Java {
            format!("int f(int[] ns, String[] ss) {{ {locals} {before}{after} }}")
        } else {
            format!("fun f(ns: IntArray, ss: Array<String>): Int {{ {locals}; {before}{after} }}")
        };
        let text = format!("class String {{}} class A {{ {method} }}");
        assert_eq!(&first(language, &text, before), expected, "{statement}");
    }
}

/// Only the condition of a statement expects a boolean: its body is a
/// statement, and a branch of a Kotlin `if` has the type of the whole.
#[test]
fn only_the_condition_of_a_statement_expects_a_boolean() {
    assert_first(
        Language::Java,
        &[
            ("if (v|) {}", "vb"),
            ("while (v|) {}", "vb"),
            ("do {} while (v|);", "vb"),
            ("if (vb) v|", "va"),
            ("if (vb) {} else v|", "va"),
            ("while (vb) v|", "va"),
            ("do v| while (vb);", "va"),
        ],
    );
    assert_first(
        Language::Kotlin,
        &[
            ("if (v|) {}", "vb"),
            ("while (v|) {}", "vb"),
            ("do {} while (v|)", "vb"),
            ("while (vb) v|", "va"),
            ("val r: String = if (vb) v|", "vc"),
            ("val r: String = if (vb) vc else v|", "vc"),
        ],
    );
}

/// An operand of a comparison, an index and the body of a lambda have a type
/// of their own, not the type of the expression around them.
#[test]
fn a_nested_operand_does_not_take_the_type_around_it() {
    assert_first(
        Language::Java,
        &[
            ("boolean r = va < v|;", "va"),
            ("if (va == v|) {}", "va"),
            ("String r = ss[v|];", "va"),
            ("ss[v|] = vc;", "va"),
            (
                "java.util.function.Supplier<String> r = () -> { return v|; };",
                "va",
            ),
            ("boolean r = va == 0 && v|;", "vb"),
        ],
    );
    assert_first(
        Language::Kotlin,
        &[
            ("val r: Boolean = va < v|", "va"),
            ("if (va == v|) {}", "va"),
            ("val r: String = ss[v|]", "va"),
        ],
    );
}

/// A Kotlin named argument expects the type of the parameter it names.
#[test]
fn a_named_argument_expects_its_parameters_type() {
    let text = "class Item\nfun take(count: Int, item: Item) {}\n\
                fun f(va: Int, vb: Item) { take(item = v, count = 1) }";
    assert_eq!(first(Language::Kotlin, text, "item = v"), "vb");
}

/// Each argument a variable number of arguments takes expects its element.
#[test]
fn a_variadic_argument_expects_the_element_type() {
    let java = "class Item {}\nclass A { void take(int n, Item... items) {}\n\
                void f(int va, Item vb) { take(1, vb, v); } }";
    assert_eq!(first(Language::Java, java, "vb, v"), "vb");
    let kotlin = "class Item\nfun take(n: Int, vararg items: Item) {}\n\
                  fun f(va: Int, vb: Item) { take(1, vb, v) }";
    assert_eq!(first(Language::Kotlin, kotlin, "vb, v"), "vb");
}

/// A Kotlin `throw` expects `kotlin.Throwable`, which needs no JDK.
#[test]
fn a_kotlin_throw_expects_a_throwable() {
    let text = "fun f(va: Int, vb: Throwable) { throw v }";
    let mut db = TestDb::new();
    db.add_kotlin("package kotlin\nopen class Throwable");
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let found = completion(db.db(), file, end_of(text, "throw v"));
    assert_eq!(found.items[0].label, "vb");
}

/// A type after its package takes the expected type as a plain one does.
#[test]
fn a_qualified_type_matches_the_expected_type() {
    let text = "class A { p.q.Shell x = new p.q.Sh(); }";
    let mut db = TestDb::new();
    db.add_java("package p.q;\npublic class Shape {}");
    db.add_java("package p.q;\npublic class Shell {}");
    let file = db.add_java(text).0;
    db.seal_workspace();
    let found = completion(db.db(), file, end_of(text, "new p.q.Sh"));
    assert_eq!(labels(&found), ["Shell", "Shape"]);
}

/// REQ-8775: the members of a receiver take the expected type that names
/// take, in code that isn't finished too.
#[test]
fn a_member_takes_the_expected_type_of_unfinished_code() {
    let java = "class Item {}\nclass Box { int va; Item vb; }\n\
                class A { void take(int n, Item i) {} void f(Box b) { ";
    let kotlin = "class Item\nclass Box { val va: Int = 1; val vb: Item = Item() }\n\
                  fun take(n: Int, i: Item) {}\nfun f(b: Box) { ";
    for (language, header, open) in [
        (Language::Java, java, "take(1, b.v"),
        (Language::Java, java, "take(1, b.v }"),
        (Language::Java, java, "take(1, b.v; int x = 1; } }"),
        (Language::Java, java, "Item i = b.v"),
        (Language::Kotlin, kotlin, "take(1, b.v"),
        (Language::Kotlin, kotlin, "take(1, b.v\n val x = 1 }"),
        (Language::Kotlin, kotlin, "take(i = b.v"),
        (Language::Kotlin, kotlin, "val i: Item = b.v"),
    ] {
        let text = format!("{header}{open}");
        assert_eq!(first(language, &text, "b.v"), "vb", "{open}");
    }
}

/// REQ-8775: so do the members of an anonymous class.
#[test]
fn a_member_of_an_anonymous_class_takes_the_expected_type() {
    let kotlin = "class Item\nfun f() {\n    val o = object { val va: Int = 1; \
                  val vb: Item = Item(); fun vc(): Item = Item() }\n    \
                  val i: Item = o.v\n}";
    let mut db = TestDb::new();
    let file = db.add_kotlin(kotlin).0;
    db.seal_workspace();
    let found = completion(db.db(), file, end_of(kotlin, "= o.v"));
    assert_eq!(labels(&found)[..3], ["vb", "vc", "va"]);
}

/// The labels after `needle` in the last of `files`, best first.
fn ranked(files: &[(&str, &str, Language)], needle: &str) -> Vec<String> {
    let mut db = TestDb::new();
    let mut last = None;
    for &(path, text, language) in files {
        last = Some((db.add_file_at(path, text, language).0, text));
    }
    db.seal_workspace();
    let (file, text) = last.unwrap();
    let found = completion(db.db(), file, end_of(text, needle));
    labels(&found).into_iter().map(str::to_owned).collect()
}

/// A class with members of the type `Item` and of others, half of which
/// write no type: `vb`, `vc`, `vd` and `vf` are an `Item`.
const INFERRED: &str = "class Item\nclass Other\nclass Box {\n    val va = Other()\n    \
    val vb = Item()\n    val vc: Item = Item()\n    fun vd() = Item()\n    \
    fun ve() = Other()\n    val vf get() = Item()\n    fun vg() {}\n}\n";

/// REQ-8775: a Kotlin member that writes no type takes the expected type as
/// one that writes it does, on a receiver and by its name alone.
#[test]
fn a_member_with_an_inferred_type_takes_the_expected_type() {
    let expected = ["vb", "vc", "vd", "vf", "va", "ve", "vg"];
    let receiver = format!("{INFERRED}fun f(b: Box) {{\n    val i: Item = b.v\n}}");
    let found = ranked(&[("A.kt", &receiver, Language::Kotlin)], "= b.v");
    assert_eq!(found[..7], expected);
    let class = INFERRED.trim_end().trim_end_matches('}');
    let name = format!("{class}    fun x() {{ val i: Item = v }}\n}}");
    let found = ranked(&[("A.kt", &name, Language::Kotlin)], "Item = v");
    let members: Vec<_> = found
        .iter()
        .filter(|l| expected.contains(&l.as_str()))
        .collect();
    assert_eq!(members, expected.iter().collect::<Vec<_>>());
}

/// REQ-8775: so do the members of an anonymous and of a local class.
#[test]
fn a_body_class_member_with_an_inferred_type_takes_the_expected_type() {
    let members = "val va = Other(); val vb = Item(); val vc: Item = Item(); \
                   fun vd() = Item(); fun ve() = Other()";
    for value in [
        format!("val o = object {{ {members} }}"),
        format!("class Local {{ {members} }}\n    val o = Local()"),
    ] {
        let text =
            format!("class Item\nclass Other\nfun f() {{\n    {value}\n    val i: Item = o.v\n}}");
        let found = ranked(&[("A.kt", &text, Language::Kotlin)], "= o.v");
        assert_eq!(found[..5], ["vb", "vc", "vd", "va", "ve"], "{value}");
    }
}

/// REQ-8775: so do extensions.
#[test]
fn an_extension_with_an_inferred_type_takes_the_expected_type() {
    let text = "class Item\nclass Other\nclass Box\nfun Box.va() = Other()\n\
                fun Box.vb() = Item()\nfun Box.vc(): Item = Item()\nval Box.vd get() = Item()\n\
                fun f(b: Box) {\n    val i: Item = b.v\n}";
    let found = ranked(&[("A.kt", text, Language::Kotlin)], "= b.v");
    assert_eq!(found[..4], ["vb", "vc", "vd", "va"]);
}

/// REQ-8775: Java reads the type of a Kotlin getter and method the same way.
#[test]
fn a_kotlin_member_with_an_inferred_type_takes_the_type_java_expects() {
    let java = "class A { void f(Box b) { Item i = b.; } }";
    let found = ranked(
        &[
            ("Box.kt", INFERRED, Language::Kotlin),
            ("A.java", java, Language::Java),
        ],
        "= b.",
    );
    assert_eq!(found[..4], ["getVb", "getVc", "getVf", "vd"]);
}

/// The bodies whose type a request infers: none where nothing expects a
/// type, and otherwise no more than the list can hold, whatever the number
/// of members that write no type.
#[test]
fn a_request_infers_only_the_types_of_the_members_it_can_keep() {
    let mut class = "class Item\nclass Box {\n".to_owned();
    for i in 0..3 * LIMIT {
        class.push_str(&format!("    val p{i} = Item()\n"));
    }
    class.push_str("}\n");
    for (statement, inferred) in [
        ("val i: Item = b.", 1..=LIMIT + 1),
        ("val i: Item = b.p299", 1..=1),
        ("b.", 0..=0),
    ] {
        let text = format!("fun f(b: Box) {{\n    {statement}\n}}");
        let logs = std::sync::Arc::new(parking_lot::Mutex::new(None));
        let mut db = TestDb::with_logs(logs.clone());
        db.add_file_at("Box.kt", &class, Language::Kotlin);
        let file = db.add_file_at("A.kt", &text, Language::Kotlin).0;
        db.seal_workspace();
        *logs.lock() = Some(Vec::new());
        let found = completion(db.db(), file, end_of(&text, statement));
        assert!(!found.items.is_empty(), "{statement}");
        let log = logs.lock().take().unwrap();
        let count = log
            .iter()
            .filter(|e| e.contains("implicit_return("))
            .count();
        assert!(inferred.contains(&count), "{statement}: {count}");
    }
}
