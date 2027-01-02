// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A Java file that creates an instance of a Kotlin class of the workspace
//! gets the error that javac 25 reports for the class file kotlinc 2.5.0
//! writes of it, and a Kotlin file the one kotlinc reports.

use vlie_diagnostics::DiagnosticKind::{
    self, AbstractTypeInstantiation, InaccessibleMember, InvalidArgumentCount, KInvisibleReference,
    KUnresolvedReference, MethodReferenceInaccessible,
};
use vlie_salsa::{Language, TestDb};

const CLASSES: &str = "package q
object Obj
data object Data
class C { companion object }
class Named { companion object Factory }
class Outer { object Nested }
enum class E { A }
enum class Sized(val n: Int) { A(1) }
annotation class Ann
class OnlyPrivate private constructor()
class Plain
open class Open
class Defaults(val x: Int = 1)
";

/// Each diagnostic of the bodies of `text`, a file at `path` beside
/// [`CLASSES`]: its kind and the source it is at.
fn reported(path: &str, language: Language, text: &str) -> Vec<(DiagnosticKind, String)> {
    let mut db = TestDb::new();
    db.add_file_at("q/Classes.kt", CLASSES, Language::Kotlin);
    let (file, _) = db.add_file_at(path, text, language);
    db.seal_workspace();
    vlie_inference_bodies::type_diagnostics(db.db(), file)
        .iter()
        .map(|d| {
            (
                d.kind,
                text[std::ops::Range::<usize>::from(d.range)]
                    .trim()
                    .to_string(),
            )
        })
        .collect()
}

fn java(class: &str) -> Vec<(DiagnosticKind, String)> {
    let text = format!("package p; import q.*; interface Make {{ Object make(); }} {class}");
    reported("p/Use.java", Language::Java, &text)
}

#[test]
fn java_creates_no_kotlin_singleton() {
    for (creation, kind) in [
        ("new Obj()", InaccessibleMember),
        ("new Obj() { }", InaccessibleMember),
        ("new Data()", InaccessibleMember),
        ("new C.Companion()", InaccessibleMember),
        ("new Named.Factory()", InaccessibleMember),
        ("new Outer.Nested()", InaccessibleMember),
        ("new OnlyPrivate()", InaccessibleMember),
        ("new Obj(1)", InvalidArgumentCount),
        ("new E()", AbstractTypeInstantiation),
        ("new Sized(1)", AbstractTypeInstantiation),
        ("new Ann()", AbstractTypeInstantiation),
    ] {
        let class = format!("class Use {{ Object o = {creation}; }}");
        assert_eq!(java(&class), [(kind, creation.to_string())], "{creation}");
    }
}

#[test]
fn java_creates_a_kotlin_class_with_a_public_constructor() {
    for creation in [
        "new Plain()",
        "new Open()",
        "new Open() { }",
        "new Defaults()",
        "new Defaults(2)",
        "new C()",
        "Obj.INSTANCE",
        "C.Companion",
    ] {
        let class = format!("class Use {{ Object o = {creation}; }}");
        let found = java(&class);
        assert!(found.is_empty(), "{creation}: {found:?}");
    }
}

#[test]
fn java_references_only_a_constructor_it_can_call() {
    for (class, accessible) in [
        ("Obj", false),
        ("Data", false),
        ("C.Companion", false),
        ("OnlyPrivate", false),
        ("Plain", true),
        ("Defaults", true),
    ] {
        let kinds: Vec<_> = java(&format!("class Use {{ Make make = {class}::new; }}"))
            .into_iter()
            .map(|(kind, _)| kind)
            .collect();
        let expected: &[_] = if accessible {
            &[]
        } else {
            &[MethodReferenceInaccessible]
        };
        assert_eq!(kinds, expected, "{class}::new");
    }
}

/// That the class is final or an enum is reported at the `extends` clause,
/// apart from its constructor. javac checks no implicit call of an enum's.
#[test]
fn a_java_subclass_calls_the_private_constructor_of_an_object() {
    for (class, expected) in [
        ("class Use extends Obj { }", &[InaccessibleMember] as &[_]),
        (
            "class Use extends Obj { Use() { super(); } }",
            &[InaccessibleMember],
        ),
        ("class Use extends C.Companion { }", &[InaccessibleMember]),
        ("class Use extends OnlyPrivate { }", &[InaccessibleMember]),
        ("class Use extends E { }", &[]),
        (
            "class Use extends E { Use() { super(); } }",
            &[InaccessibleMember],
        ),
        ("class Use extends Plain { }", &[]),
        ("class Use extends Open { Use() { super(); } }", &[]),
    ] {
        let kinds: Vec<_> = java(class).into_iter().map(|(kind, _)| kind).collect();
        assert_eq!(kinds, expected, "{class}");
    }
}

/// kotlinc names no constructor of an object, so the name is unresolved, and
/// that of a class with a private one is invisible.
#[test]
fn kotlin_sees_no_constructor_of_an_object() {
    for (expression, expected) in [
        ("Obj()", &[(KUnresolvedReference, "Obj")] as &[_]),
        ("Data()", &[(KUnresolvedReference, "Data")]),
        ("C.Companion()", &[(KUnresolvedReference, "Companion")]),
        ("Outer.Nested()", &[(KUnresolvedReference, "Nested")]),
        ("::Obj", &[(KUnresolvedReference, "Obj")]),
        ("OnlyPrivate()", &[(KInvisibleReference, "OnlyPrivate")]),
        ("Plain()", &[]),
        ("::Plain", &[]),
        ("Obj", &[]),
    ] {
        let text = format!("package p\nimport q.*\nval use = {expression}\n");
        let found = reported("p/Use.kt", Language::Kotlin, &text);
        let found: Vec<_> = found
            .iter()
            .map(|(kind, at)| (*kind, at.as_str()))
            .collect();
        assert_eq!(found, expected, "{expression}");
    }
}
