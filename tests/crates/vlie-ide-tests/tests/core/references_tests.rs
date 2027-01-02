// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::prelude::*;
use rowan::TextSize;
use vlie_salsa::TestDb;

use vlie_ide_symbol_queries::references::*;
use vlie_ide_symbol_queries::symbol_at;

pub(super) fn at(text: &str, needle: &str, nth: usize) -> TextSize {
    TextSize::from(text.match_indices(needle).nth(nth).unwrap().0 as u32)
}

/// The references to the symbol at the `nth` match of `needle`, as
/// `(file, start, kind)`.
pub(super) fn refs(
    db: &TestDb,
    file: SourceFile,
    text: &str,
    needle: &str,
    nth: usize,
    declaration: bool,
) -> Vec<(FileId, TextSize, ReferenceKind)> {
    let symbol = symbol_at(db.db(), file, at(text, needle, nth)).unwrap();
    find_references(db.db(), &symbol, declaration)
        .into_iter()
        .map(|r| (r.file, r.range.start(), r.kind))
        .collect()
}

/// REQ-9930: a Kotlin operator calls a function without spelling its
/// name, so the operator is the reference, and an operand that spells the
/// name of another declaration isn't one.
#[test]
fn an_operator_and_no_operand_references_the_function_it_calls() {
    let text = "class Money(val n: Int) { operator fun plus(o: Money): Money = o\n\
                    operator fun get(i: Int): Money = this\n\
                    operator fun contains(i: Int): Boolean = true\n\
                    operator fun unaryMinus(): Money = this\n\
                    operator fun invoke(): Money = this }\n\
                    class H(val plus: Money, val get: Int, val contains: Money, \
                    val unaryMinus: Money, val invoke: Money, val v: Money)\n\
                    fun f(a: Money, h: H) { a + h.plus\n a[h.get]\n h.get in h.contains\n\
                    -h.unaryMinus\n h.invoke.n\n\
                    when (1) { in h.contains -> {} }\n\
                    a.plus(a) }\n\
                    fun g(plus: Money, a: Money) { a + plus }";
    let mut db = TestDb::new();
    let (file, id) = db.add_kotlin(text);
    db.seal_workspace();
    assert_eq!(
        refs(&db, file, text, "plus", 0, false),
        [
            (id, at(text, "+ h.plus", 0), ReferenceKind::Operator),
            (id, at(text, "plus(a)", 0), ReferenceKind::Read),
            (id, at(text, "+ plus", 0), ReferenceKind::Operator),
        ]
    );
    for (name, operators) in [
        ("get(i", &["[h.get]"][..]),
        ("contains(i", &["in h.contains\n", "in h.contains ->"]),
        ("unaryMinus()", &["-h.unaryMinus"]),
        ("invoke()", &[]),
    ] {
        let expected: Vec<_> = operators
            .iter()
            .map(|operator| (id, at(text, operator, 0), ReferenceKind::Operator))
            .collect();
        assert_eq!(refs(&db, file, text, name, 0, false), expected, "{name}");
    }
    // The operand's name still leads to the property it reads.
    assert_eq!(
        refs(&db, file, text, "plus: Money, val", 0, false),
        [(id, at(text, "plus\n", 0), ReferenceKind::Read)]
    );
    assert_eq!(
        definition_at(&db, file, text, "plus }", 0),
        Some(at(text, "plus: Money, a", 0))
    );
}

/// REQ-9930, REQ-9929: each operator is a reference of the function it
/// calls, a member or an extension, and go to definition, references,
/// hover and highlights at the start of the range it reports lead to that
/// function, also where an operand touches the operator.
#[test]
fn every_operator_form_references_its_function() {
    let functions = [
        ("plus(o: V): V = this", &["+ b"][..]),
        ("unaryMinus(): V = this", &["-a"]),
        ("not(): V = this", &["!a"]),
        ("contains(i: Int): Boolean = true", &["in a", "in b"]),
        ("compareTo(o: V): Int = 0", &["< b", ">= b"]),
        ("rangeTo(o: V): V = this", &[".. b"]),
        ("rangeUntil(o: V): V = this", &["..< b"]),
        ("inc(): V = this", &["++\n", "++v"]),
        ("dec(): V = this", &["--\n"]),
        ("timesAssign(o: V) {}", &["*= b"]),
        ("minus(o: V): V = this", &["-= b"]),
        ("get(i: Int): V = this", &["[1]\n"]),
        ("set(i: Int, o: V) {}", &["[2] = b"]),
    ];
    let uses = "fun f(a: V, b: V) { var v = a\n a + b\n -a\n !a\n 1 in a\n 1 !in b\n \
                    a < b\n a >= b\n a .. b\n a ..< b\n v++\n ++v\n v--\n v *= b\n v -= b\n \
                    a[1]\n a[2] = b\n }\n";
    let compact = "fun f(a: V, b: V) { var v = a\n a+b\n -a\n !a\n 1 in a\n 1 !in b\n \
                       a<b\n a>=b\n a..b\n a..<b\n v++\n ++v\n v--\n v*=b\n v-=b\n \
                       a[1]\n a[2]=b\n }\n";
    for (member, spaced) in [(true, true), (true, false), (false, true), (false, false)] {
        let uses = if spaced { uses } else { compact };
        let declared: String = functions
            .iter()
            .map(|(function, _)| {
                let receiver = if member { "" } else { "V." };
                format!("operator fun {receiver}{function}\n")
            })
            .collect();
        let text = if member {
            format!("package p\nclass V {{\n{declared}}}\n{uses}")
        } else {
            format!("package p\nclass V\n{declared}{uses}")
        };
        let mut db = TestDb::new();
        let (file, id) = db.add_kotlin(&text);
        db.seal_workspace();
        let body = text.find("fun f(").unwrap();
        for (function, operators) in functions {
            let expected: Vec<_> = operators
                .iter()
                .map(|operator| {
                    let written = if spaced || operator.contains("in ") {
                        (*operator).to_owned()
                    } else {
                        operator.replace(' ', "")
                    };
                    let start = body + text[body..].find(&written).unwrap();
                    (id, TextSize::from(start as u32), ReferenceKind::Operator)
                })
                .collect();
            assert_eq!(
                refs(&db, file, &text, function, 0, false),
                expected,
                "{function}"
            );
            let declaration = at(&text, function, 0);
            for &(_, offset, _) in &expected {
                let symbol = symbol_at(db.db(), file, offset).unwrap();
                let from_operator: Vec<_> = find_references(db.db(), &symbol, false)
                    .into_iter()
                    .map(|r| (r.file, r.range.start(), r.kind))
                    .collect();
                assert_eq!(from_operator, expected, "{function}");
                let found =
                    vlie_ide_navigation_targets::navigation_ext::definition(db.db(), file, offset);
                let [vlie_ide_symbol_queries::Destination::Workspace(target)] = &found[..] else {
                    panic!("{function}: {found:?}");
                };
                assert_eq!(target.focus_range.start(), declaration, "{function}");
                assert!(
                    vlie_ide_declaration_rendering::hover(db.db(), file, offset).is_some(),
                    "{function}"
                );
                let highlighted = vlie_ide_symbol_queries::highlights(
                    db.db(),
                    &vlie_ide_symbol_queries::document::SyntaxDocument::File(file),
                    offset,
                );
                assert_eq!(highlighted.len(), operators.len() + 1, "{function}");
                assert!(highlighted.iter().any(|range| range.start() == offset));
            }
        }
    }
}

/// #757: find references on a constructor finds the `new` expressions
/// that call it, and not those that call its overload; incoming calls
/// list the caller.
#[test]
fn a_constructor_is_found_at_the_new_expressions_that_call_it() {
    let text = "class P { P(int x) {} P(int x, int y) {} }\nclass A { P f() { return new P(1, 2); } P g() { return new P(3); } }";
    let mut db = TestDb::new();
    let (file, id) = db.add_java(text);
    db.seal_workspace();
    assert_eq!(
        refs(&db, file, text, "P(int x, int y)", 0, false),
        [(id, at(text, "P(1, 2)", 0), ReferenceKind::Read)]
    );
    let two = symbol_at(db.db(), file, at(text, "P(int x, int y)", 0)).unwrap();
    let callers: Vec<String> =
        vlie_ide_navigation_targets::navigation_ext::incoming_calls(db.db(), &two)
            .into_iter()
            .map(|call| call.item.name.to_string())
            .collect();
    assert_eq!(callers, ["f"]);
}

/// REQ-9905, ADR-0439: find references on a Kotlin property finds the
/// Java calls of its accessors, and definition on one leads back to it.
#[test]
fn a_kotlin_property_is_found_at_its_java_accessor_calls() {
    let kt = "package p\nclass Box { var size: Int = 0 }";
    let java = "package q;\nimport p.Box;\nclass User { int f(Box b) { b.setSize(2); return b.getSize(); } }";
    let mut db = TestDb::new();
    let (kt_file, _) = db.add_kotlin(kt);
    let (java_file, java_id) = db.add_java(java);
    db.seal_workspace();
    let found: Vec<_> = refs(&db, kt_file, kt, "size", 0, false)
        .into_iter()
        .filter(|(file, _, _)| *file == java_id)
        .map(|(_, start, _)| start)
        .collect();
    assert_eq!(found, [at(java, "setSize", 0), at(java, "getSize", 0)]);
    let back = vlie_ide_navigation_targets::navigation_ext::definition(
        db.db(),
        java_file,
        at(java, "getSize", 0),
    );
    assert!(
        matches!(&back[..], [vlie_ide_symbol_queries::Destination::Workspace(t)] if t.focus_range.start() == at(kt, "size", 0)),
        "{back:?}"
    );
}

/// Where definition on the `nth` match of `needle` in `file` leads, as
/// an offset in a workspace file.
pub(super) fn definition_at(
    db: &TestDb,
    file: SourceFile,
    text: &str,
    needle: &str,
    nth: usize,
) -> Option<TextSize> {
    match &vlie_ide_navigation_targets::navigation_ext::definition(
        db.db(),
        file,
        at(text, needle, nth),
    )[..]
    {
        [vlie_ide_symbol_queries::Destination::Workspace(t)] => Some(t.focus_range.start()),
        _ => None,
    }
}

/// REQ-9905: a setter's parameter hides a member in the setter alone.
#[test]
fn definition_in_a_getter_skips_the_setter_parameter() {
    let text = "class C(val value: String) {\n  var x: String = \"\"\n    \
                    get() { return value.trim() }\n    set(value) { field = value } }";
    let mut db = TestDb::new();
    let (file, _) = db.add_kotlin(text);
    db.seal_workspace();
    assert_eq!(
        definition_at(&db, file, text, "value.trim", 0),
        Some(at(text, "value: String", 0))
    );
    assert_eq!(
        definition_at(&db, file, text, "value }", 0),
        Some(at(text, "value) {", 0))
    );
}

/// ADR-0679: go to definition on a Java call of a Kotlin property's
/// setter, which kotlinc appends after the class's members, lands on
/// the property, and hover there shows its Java-style declaration.
#[test]
fn definition_on_a_java_setter_call_lands_on_the_kotlin_property() {
    let kt = "package p\nclass Box {\n  fun clear() {}\n  var size: Int = 0\n}";
    let java =
        "package q;\nimport p.Box;\nclass User { void f(Box b) { b.setSize(2); b.clear(); } }";
    let mut db = TestDb::new();
    db.add_kotlin(kt);
    let (java_file, _) = db.add_java(java);
    db.seal_workspace();
    assert_eq!(
        definition_at(&db, java_file, java, "setSize", 0),
        Some(at(kt, "size", 0))
    );
    assert_eq!(
        definition_at(&db, java_file, java, "clear", 0),
        Some(at(kt, "clear", 0))
    );
    let hover =
        vlie_ide_declaration_rendering::hover(db.db(), java_file, at(java, "setSize", 0)).unwrap();
    assert!(
        hover.markdown.contains("void setSize(int"),
        "{}",
        hover.markdown
    );
}

/// ADR-0679: what a companion object and an object put on the JVM, a
/// static field, a static copy of a `@JvmStatic` function and the
/// `INSTANCE` field, leads from Java to the Kotlin declaration, and find
/// references on the Kotlin declaration counts the Java use.
#[test]
fn kotlin_static_members_lead_from_java_to_their_declarations() {
    let kt = "package p\nclass Outer {\n  companion object {\n    @JvmField val NAME = \"n\"\n    \
                  @JvmStatic fun make(): Int = 1\n  }\n}\nobject Reg { fun ping(): Int = 1 }";
    let java = "package q;\nimport p.Outer;\nimport p.Reg;\n\
                    class User { Object f() { Reg.INSTANCE.ping(); Outer.make(); return Outer.NAME; } }";
    let mut db = TestDb::new();
    let (kt_file, _) = db.add_kotlin(kt);
    let (java_file, java_id) = db.add_java(java);
    db.seal_workspace();
    assert_eq!(
        definition_at(&db, java_file, java, "NAME", 0),
        Some(at(kt, "NAME", 0))
    );
    assert_eq!(
        definition_at(&db, java_file, java, "make", 0),
        Some(at(kt, "make", 0))
    );
    assert_eq!(
        definition_at(&db, java_file, java, "INSTANCE", 0),
        Some(at(kt, "Reg", 0))
    );
    let make = refs(&db, kt_file, kt, "make", 0, false);
    assert!(
        make.contains(&(java_id, at(java, "make", 0), ReferenceKind::Read)),
        "{make:?}"
    );
    let name = refs(&db, kt_file, kt, "NAME", 0, false);
    assert!(
        name.contains(&(java_id, at(java, "NAME", 0), ReferenceKind::Read)),
        "{name:?}"
    );
}

/// ADR-0679: a Kotlin top-level function `@JvmName` renames for Java is
/// one symbol under both names: definition on the Java call lands on it,
/// and find references counts the Java call and the Kotlin one.
#[test]
fn a_renamed_top_level_function_is_one_symbol_in_both_languages() {
    let kt = "package p\n@JvmName(\"topIt\")\nfun top(): Int = 1\nfun other(): Int = top()";
    let java = "package q;\nclass User { int f() { return p.BoxKt.topIt(); } }";
    let mut db = TestDb::new();
    let (kt_file, kt_id) = db.add_file_at("/w/p/Box.kt", kt, vlie_salsa::Language::Kotlin);
    let (java_file, java_id) = db.add_java(java);
    db.seal_workspace();
    // `top(): Int` is the declaration, past the `@JvmName` that spells
    // `topIt`.
    assert_eq!(
        definition_at(&db, java_file, java, "topIt", 0),
        Some(at(kt, "top(): Int", 0))
    );
    let found: Vec<_> = refs(&db, kt_file, kt, "top(): Int", 0, false)
        .into_iter()
        .map(|(file, start, _)| (file, start))
        .collect();
    assert!(
        found.contains(&(java_id, at(java, "topIt", 0))),
        "{found:?}"
    );
    assert!(found.contains(&(kt_id, at(kt, "top()", 1))), "{found:?}");
}

/// ADR-0679: Java sees the parts of a `@JvmMultifileClass` facade as one
/// class, so a call of a function another part declares resolves, and
/// definition on it lands in that part's file.
#[test]
fn a_java_call_reaches_every_part_of_a_multifile_facade() {
    let head = "@file:JvmName(\"Util\")\n@file:JvmMultifileClass\npackage p\n";
    let a = format!("{head}fun first(): Int = 1");
    let b = format!("{head}fun second(): Int = 2");
    let java = "package q;\nclass User { int f() { return p.Util.first() + p.Util.second(); } }";
    let mut db = TestDb::new();
    let (_, a_id) = db.add_file_at("/w/p/A.kt", &a, vlie_salsa::Language::Kotlin);
    let (_, b_id) = db.add_file_at("/w/p/B.kt", &b, vlie_salsa::Language::Kotlin);
    let (java_file, _) = db.add_java(java);
    db.seal_workspace();
    for (name, file, text) in [("first", a_id, &a), ("second", b_id, &b)] {
        let found = vlie_ide_navigation_targets::navigation_ext::definition(
            db.db(),
            java_file,
            at(java, name, 0),
        );
        assert!(
            matches!(&found[..], [vlie_ide_symbol_queries::Destination::Workspace(t)]
                    if t.file == file && t.focus_range.start() == at(text, name, 0)),
            "{name}: {found:?}"
        );
    }
}

/// REQ-9929: a member named after `?.` is found, and go to definition on
/// it leads to the member.
#[test]
fn a_member_of_a_safe_call_is_found() {
    let kt = "class K { var size = 0\n fun grow() {} }\n\
                  fun f(k: K?) { k?.size\n k?.size = 1\n k?.grow() }";
    let mut db = TestDb::new();
    let (file, id) = db.add_kotlin(kt);
    db.seal_workspace();
    assert_eq!(
        refs(&db, file, kt, "size", 0, false),
        [
            (id, at(kt, "size", 1), ReferenceKind::Read),
            (id, at(kt, "size", 2), ReferenceKind::Write),
        ]
    );
    assert_eq!(
        refs(&db, file, kt, "grow", 0, false),
        [(id, at(kt, "grow", 1), ReferenceKind::Read)]
    );
    for (name, nth) in [("size", 1), ("size", 2), ("grow", 1)] {
        assert_eq!(
            definition_at(&db, file, kt, name, nth),
            Some(at(kt, name, 0)),
            "{name} {nth}"
        );
    }
}

/// Regression: in a synced compilation whose Java and Kotlin sources share
/// one platform (`kotlin_platform: None`), Go to Implementation and Find
/// References starting from a Java call to `Runnable.run` still reach a
/// Kotlin class overriding `run()`.
#[test]
fn java_to_kotlin_override_references_and_implementations_in_shared_platform_compilation() {
    use std::collections::BTreeMap;

    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let java = "package p;\nclass Caller { void invoke(Runnable r) { r.run(); } }\n";
    let kt = "package p\nclass Job : Runnable {\n    override fun run() {}\n}\nfun trigger(j: Job) { j.run() }\n";
    let mut db = TestDb::new();
    let (java_file, java_id) = db.add_java(java);
    let (_, kt_id) = db.add_kotlin(kt);
    db.seal_workspace();
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), std::sync::Arc::from([jdk.clone()]));
    db.db_mut().set_classpath(classpath);

    let main = vlie_salsa::CompilationId {
        module: SmolStr::new(":app"),
        name: SmolStr::new("main"),
    };
    let by_file = BTreeMap::from([(java_id, main.clone()), (kt_id, main.clone())]);
    let compilations = BTreeMap::from([(main, vlie_salsa::Compilation::default())]);
    let table = vlie_salsa::FileCompilations::new(db.db(), by_file, compilations);
    db.db_mut().set_file_compilations(table);

    let impls = vlie_ide_symbol_queries::implementation::implementation(
        db.db(),
        java_file,
        at(java, "run", 0),
    );
    assert!(
        impls.iter().any(|t| t.file == kt_id),
        "Go to Implementation on Java Runnable.run must include Kotlin Job.run: {impls:?}"
    );

    let found = refs(&db, java_file, java, "run", 0, true);
    assert!(
        found
            .iter()
            .any(|&(file, offset, _)| file == kt_id && offset == at(kt, "run", 1)),
        "Find References on Java Runnable.run must include Kotlin Job.run() call: {found:?}"
    );
}
