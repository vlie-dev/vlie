// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextSize;
use vlie_hir_queries::DefKind;
use vlie_ide_navigation_targets::hierarchy_calls::{incoming_calls, outgoing_calls};
use vlie_ide_navigation_targets::navigation_ext::{callable_item, declaration};
use vlie_ide_symbol_queries::hierarchy::{HierarchyItem, callables_at};
use vlie_ide_symbol_queries::navigation::{Destination, NavTarget};
use vlie_ide_symbol_queries::structure::SymbolKind;
use vlie_salsa::{SourceFile, TestDb, VlieDatabase};

fn at(text: &str, needle: &str, nth: usize) -> TextSize {
    TextSize::from(text.match_indices(needle).nth(nth).unwrap().0 as u32)
}

fn names(items: impl IntoIterator<Item = HierarchyItem>) -> Vec<String> {
    items.into_iter().map(|i| i.name.to_string()).collect()
}

/// The one callable the name at `offset` denotes.
fn only_callable<'db>(db: &'db VlieDatabase, file: SourceFile, offset: TextSize) -> DefKind<'db> {
    let found = callables_at(db, file, offset);
    assert_eq!(found.len(), 1);
    found[0]
}

fn in_workspace(destination: &Destination) -> &NavTarget {
    match destination {
        Destination::Workspace(target) => target,
        Destination::Library(location) => panic!("a library destination: {location:?}"),
    }
}

/// REQ-9847: a method reference calls its target, in Java and Kotlin.
#[test]
fn a_method_reference_is_an_incoming_call() {
    let java =
        "class A { void leaf() {} Runnable r() { return this::leaf; } void direct() { leaf(); } }";
    let kotlin = "class A {\n  fun leaf() {}\n  fun r(): () -> Unit = this::leaf\n  fun direct() { leaf() }\n}";
    for (language, text) in [
        (vlie_salsa::Language::Java, java),
        (vlie_salsa::Language::Kotlin, kotlin),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(text, language).0;
        db.seal_workspace();
        let leaf = only_callable(db.db(), file, at(text, "leaf", 0));
        let incoming = incoming_calls(db.db(), &leaf);
        assert_eq!(
            names(incoming.iter().map(|c| c.item.clone())),
            ["r", "direct"],
            "{language:?}"
        );
        let call = &incoming[0].from_ranges;
        assert_eq!(call.len(), 1);
        assert_eq!(&text[call[0]], "leaf");
    }
}

#[test]
fn calls_are_grouped_by_caller_and_by_callee() {
    let text =
        "class A { void leaf() {} void mid() { leaf(); leaf(); } void top() { mid(); leaf(); } }";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    let leaf = only_callable(db.db(), file, at(text, "leaf", 0));
    let incoming = incoming_calls(db.db(), &leaf);
    let callers: Vec<(String, usize)> = incoming
        .iter()
        .map(|c| (c.item.name.to_string(), c.from_ranges.len()))
        .collect();
    assert_eq!(callers, [("mid".to_owned(), 2), ("top".to_owned(), 1)]);

    let top = only_callable(db.db(), file, at(text, "top", 0));
    let outgoing = outgoing_calls(db.db(), &top);
    assert_eq!(names(outgoing.into_iter().map(|c| c.item)), ["mid", "leaf"]);
}

/// A Kotlin property is a callable: a function that reads it calls its
/// getter, so the property is among the function's outgoing calls and
/// the function among the property's incoming ones.
#[test]
fn a_kotlin_property_is_in_the_call_hierarchy() {
    let text = "class A {\n  fun leaf(): Int = 1\n  val size: Int = 2\n  \
                    fun top(): Int { leaf(); return size }\n}";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let size = only_callable(db.db(), file, at(text, "size", 0));
    assert!(matches!(size, DefKind::Property(_)));
    let incoming = incoming_calls(db.db(), &size);
    assert_eq!(names(incoming.into_iter().map(|c| c.item)), ["top"]);
    let top = only_callable(db.db(), file, at(text, "top", 0));
    let outgoing = outgoing_calls(db.db(), &top);
    assert_eq!(
        names(outgoing.into_iter().map(|c| c.item)),
        ["leaf", "size"]
    );
}

/// REQ-9930: a Kotlin operator calls its function, so it is in the call
/// hierarchy in both directions.
#[test]
fn an_operator_is_a_call() {
    let text = "class V\noperator fun V.plus(o: V): V = o\noperator fun V.compareTo(o: V): Int = 0\n\
                    fun top(a: V, b: V) { a + b\n a < b }";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    for (function, operator) in [("plus", "+"), ("compareTo", "<")] {
        let callee = only_callable(db.db(), file, at(text, function, 0));
        let incoming = incoming_calls(db.db(), &callee);
        assert_eq!(names(incoming.iter().map(|c| c.item.clone())), ["top"]);
        assert_eq!(&text[incoming[0].from_ranges[0]], operator);
    }
    let top = only_callable(db.db(), file, at(text, "top", 0));
    assert_eq!(
        names(outgoing_calls(db.db(), &top).into_iter().map(|c| c.item)),
        ["plus", "compareTo"]
    );
}

/// REQ-9847, REQ-9848: a write calls its accessors as a read does. `=`
/// to the property of a Java getter calls the setter, `+=` and `++` call
/// the getter and the setter, and the write to a Kotlin property calls
/// the property, each in both directions.
#[test]
fn a_write_calls_its_accessors_in_both_directions() {
    let java = "package p;\npublic class J { private int size; public int getSize() { return size; } public void setSize(int s) { size = s; } }";
    let kt = "package q\nimport p.J\nclass K { var n: Int = 0 }\nfun plain(j: J) { j.size = 1 }\n\
                  fun update(j: J, o: J?) { j.size++; j.size += 2; o?.size = 3 }\n\
                  fun read(j: J): Int = j.size\nfun own(k: K) { k.n = 1; k.n++ }";
    let mut db = TestDb::new();
    let (java_file, _) = db.add_file_at("src/p/J.java", java, vlie_salsa::Language::Java);
    let (file, _) = db.add_file_at("src/q/F.kt", kt, vlie_salsa::Language::Kotlin);
    db.seal_workspace();
    let db = db.db();
    let getter = only_callable(db, java_file, at(java, "getSize", 0));
    let setter = only_callable(db, java_file, at(java, "setSize", 0));
    let property = only_callable(db, file, at(kt, "n:", 0));
    let callers = |of: &DefKind<'_>| {
        incoming_calls(db, of)
            .into_iter()
            .map(|c| (c.item.name.to_string(), c.from_ranges.len()))
            .collect::<Vec<_>>()
    };
    let counted = |calls: &[(&str, usize)]| {
        calls
            .iter()
            .map(|&(name, calls)| (name.to_owned(), calls))
            .collect::<Vec<_>>()
    };
    assert_eq!(callers(&getter), counted(&[("update", 2), ("read", 1)]));
    assert_eq!(callers(&setter), counted(&[("plain", 1), ("update", 3)]));
    assert_eq!(callers(&property), counted(&[("own", 2)]));
    let callees = |name: &str| {
        let caller = only_callable(db, file, at(kt, name, 0));
        let mut calls: Vec<_> = outgoing_calls(db, &caller)
            .into_iter()
            .map(|c| (c.item.name.to_string(), c.from_ranges.len()))
            .collect();
        calls.sort();
        calls
    };
    assert_eq!(callees("plain"), counted(&[("setSize", 1)]));
    assert_eq!(
        callees("update"),
        counted(&[("getSize", 2), ("setSize", 3)])
    );
    assert_eq!(callees("read"), counted(&[("getSize", 1)]));
    assert_eq!(callees("own"), counted(&[("n", 2)]));
    // The hierarchy of an update starts from both accessors.
    assert!(callables_at(db, file, at(kt, "size++", 0)) == [getter, setter]);
    assert!(callables_at(db, file, at(kt, "size = 1", 0)) == [setter]);
}

/// A Kotlin accessor's body calls for its property, which stands for both
/// accessors in the hierarchy.
#[test]
fn a_call_in_an_accessor_is_a_call_of_its_property() {
    let text = "fun help(): Int = 1\n\
                    class C { var member: Int\n get() = help()\n set(v) { help() } }\n\
                    val top: Int get() = help()\n";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let help = only_callable(db.db(), file, at(text, "help", 0));
    let calls = incoming_calls(db.db(), &help);
    assert_eq!(
        calls
            .iter()
            .map(|call| (call.item.name.as_str(), call.from_ranges.len()))
            .collect::<Vec<_>>(),
        [("member", 2), ("top", 1)]
    );
}

/// REQ-9834: an overriding method, in a class or a record, is declared
/// where it's written, in Java as in Kotlin.
#[test]
fn declaration_of_an_override_is_itself() {
    let text = "interface Shape { double area(); }\n\
                    record Circle(double r) implements Shape { public double area() { return r; } }\n\
                    class Sq implements Shape { public double area() { return 1; } }";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    for n in 1..3 {
        let found = declaration(db.db(), file, at(text, "area", n));
        assert_eq!(found.len(), 1, "area #{n}");
        assert_eq!(
            in_workspace(&found[0]).focus_range.start(),
            at(text, "area", n)
        );
    }
}

#[test]
fn actual_member_navigates_to_its_owner_and_overload() {
    let common = "package p\nexpect class A { fun run(i: Int); fun run(s: String) }\nexpect class B { fun run(s: String) }";
    let platform = "package p\nactual class A { actual fun run(s: kotlin.String) {} }";
    let mut db = TestDb::new();
    let (_, common_id) = db.add_kotlin(common);
    let file = db.add_kotlin(platform).0;
    db.seal_workspace();
    let found = declaration(db.db(), file, at(platform, "run", 0));
    assert_eq!(found.len(), 1);
    let target = in_workspace(&found[0]);
    assert_eq!(target.file, common_id);
    assert_eq!(target.focus_range.start(), at(common, "run", 1));
}

/// An `actual typealias` leads to its `expect class` from its own name.
#[test]
fn declaration_of_an_actual_typealias_is_its_expect() {
    let common = "package p\nexpect class Text";
    let platform = "package p\nclass Impl\nactual typealias Text = Impl";
    let mut db = TestDb::new();
    let (_, common_id) = db.add_kotlin(common);
    let file = db.add_kotlin(platform).0;
    db.seal_workspace();
    let found = declaration(db.db(), file, at(platform, "Text", 0));
    assert_eq!(found.len(), 1);
    let target = in_workspace(&found[0]);
    assert_eq!(target.file, common_id);
    assert_eq!(target.focus_range.start(), at(common, "Text", 0));
}

#[test]
fn declaration_of_an_actual_is_its_expect() {
    let common = "package p\nexpect fun now(): Long";
    let platform = "package p\nactual fun now(): Long = 0L";
    let mut db = TestDb::new();
    let (_, common_id) = db.add_kotlin(common);
    let platform_file = db.add_kotlin(platform).0;
    db.seal_workspace();
    let at_actual = declaration(db.db(), platform_file, at(platform, "now", 0));
    assert_eq!(
        at_actual
            .iter()
            .map(|t| in_workspace(t).file)
            .collect::<Vec<_>>(),
        [common_id]
    );
    assert_eq!(
        in_workspace(&at_actual[0]).focus_range.start(),
        at(common, "now", 0)
    );
    // Outside multiplatform, a declaration is its definition.
    let java = "class J { void run() {} }";
    let (java_file, java_id) = db.add_java(java);
    db.seal_workspace();
    let plain = declaration(db.db(), java_file, at(java, "run", 0));
    assert_eq!(
        plain
            .iter()
            .map(|t| in_workspace(t).file)
            .collect::<Vec<_>>(),
        [java_id]
    );
}

#[test]
fn top_level_kotlin_property_has_property_kind_and_deterministic_outgoing_order() {
    let kt = "package p\nval seed = 1\nfun use() = seed\n";
    let mut db = TestDb::new();
    let file = db.add_kotlin(kt).0;
    db.seal_workspace();
    let seed = only_callable(db.db(), file, at(kt, "seed", 0));
    let item = callable_item(db.db(), &seed).unwrap();
    assert_eq!(item.kind, SymbolKind::Property);
    let use_fn = only_callable(db.db(), file, at(kt, "use", 0));
    let out = outgoing_calls(db.db(), &use_fn);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].item.kind, SymbolKind::Property);

    let java = "package p;\npublic class J { private int size; public int getSize() { return size; } public void setSize(int s) { size = s; } }";
    let caller = "package q\nimport p.J\nfun bump(j: J) { j.size++ }\n";
    let mut db = TestDb::new();
    db.add_file_at("src/p/J.java", java, vlie_salsa::Language::Java);
    let (file, _) = db.add_file_at("src/q/C.kt", caller, vlie_salsa::Language::Kotlin);
    db.seal_workspace();
    let bump = only_callable(db.db(), file, at(caller, "bump", 0));
    let outgoing = names(outgoing_calls(db.db(), &bump).into_iter().map(|c| c.item));
    assert_eq!(outgoing, ["getSize", "setSize"]);
}
