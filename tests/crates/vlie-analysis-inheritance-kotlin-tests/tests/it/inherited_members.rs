// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a class has to implement or to disambiguate of what it inherits.

use vlie_analysis_inheritance_kotlin::semantic::inheritance::KotlinOverrideRulesCheck as Check;
use vlie_diagnostics::DiagnosticKind::{
    self, KAbstractMemberNotImplemented as Unimplemented, KInheritedMemberConflict as Conflict,
};

use crate::case::{Case, kotlin};

fn with_types(source: &str) -> Case {
    kotlin(source).and_kotlin(
        "interface Asks { fun f(); val p: Int }
         interface AsksF { fun f() }
         interface AsksF2 { fun f() }
         interface Gives { fun f() {} }
         interface Gives2 { fun f() {} }
         interface Shared : Gives
         abstract class AbsF { abstract fun f() }
         open class HasF { open fun f() {} }
         open class FinalF { fun f() {} }
         interface Gen<T> { fun take(t: T) }",
    )
}

/// `source` has one mark, where `kind` is reported with `args`.
#[track_caller]
fn reports(source: &str, kind: DiagnosticKind, args: [&str; 2]) {
    with_types(source).reports(Check, [(kind, &args[..])]);
}

#[track_caller]
fn are_clean(sources: &[&str]) {
    for source in sources {
        with_types(source).is_clean(Check);
    }
}

#[test]
fn a_concrete_class_implements_what_it_inherits() {
    reports("class «A» : AsksF", Unimplemented, ["A", "f"]);
    reports("class «A» : AbsF()", Unimplemented, ["A", "f"]);
    reports("object «A» : AsksF", Unimplemented, ["A", "f"]);
    reports("open class «A» : AsksF", Unimplemented, ["A", "f"]);
    reports(
        "class «A» : AsksF { fun f(i: Int) {} }",
        Unimplemented,
        ["A", "f"],
    );
    are_clean(&[
        "class A : AsksF { override fun f() {} }",
        "class A : HasF(), AsksF",
        "class A : FinalF(), AsksF",
    ]);
}

#[test]
fn only_the_first_missing_member_is_named() {
    reports("class «A» : Asks", Unimplemented, ["A", "f"]);
    reports(
        "class «A» : Asks { override fun f() {} }",
        Unimplemented,
        ["A", "p"],
    );
}

#[test]
fn a_type_that_can_leave_members_open_does() {
    are_clean(&[
        "abstract class A : AsksF",
        "sealed class A : AsksF",
        "interface A : AsksF",
        "expect class A : AsksF",
    ]);
}

#[test]
fn an_enum_or_annotation_class_is_left_alone() {
    // An entry can implement the member for an enum class.
    are_clean(&["enum class A : AsksF { X { override fun f() {} } }"]);
}

#[test]
fn a_parcelize_class_gets_its_members_from_the_plugin() {
    let parcelize = "annotation class Parcelize";
    with_types("@Parcelize class A : AsksF")
        .and_kotlin(parcelize)
        .is_clean(Check);
    with_types("@Other class «A» : AsksF")
        .and_kotlin("annotation class Other")
        .reports(Check, [(Unimplemented, &["A", "f"][..])]);
    // It doesn't decide between two implementations.
    with_types("@Parcelize class «A» : Gives, Gives2")
        .and_kotlin(parcelize)
        .reports(Check, [(Conflict, &["A", "f"][..])]);
}

#[test]
fn an_unnamed_companion_is_reported_at_its_keyword() {
    reports(
        "class A { companion «object» : AsksF }",
        Unimplemented,
        ["Companion", "f"],
    );
    reports(
        "class A { companion object «N» : AsksF }",
        Unimplemented,
        ["N", "f"],
    );
}

#[test]
fn an_abstract_class_member_hides_an_interface_implementation() {
    reports("class «A» : AbsF(), Gives", Unimplemented, ["A", "f"]);
}

#[test]
fn two_implementations_of_one_signature_conflict() {
    reports("class «A» : Gives, Gives2", Conflict, ["A", "f"]);
    reports("interface «A» : Gives, Gives2", Conflict, ["A", "f"]);
    reports("abstract class «A» : Gives, Gives2", Conflict, ["A", "f"]);
    reports("class «A» : HasF(), Gives", Conflict, ["A", "f"]);
    are_clean(&[
        "class A : Gives, Gives2 { override fun f() {} }",
        "class A : HasF(), Gives { override fun f() {} }",
    ]);
}

#[test]
fn an_implementation_beside_an_abstract_member_conflicts() {
    reports("class «A» : Gives, AsksF", Conflict, ["A", "f"]);
    reports("class «A» : AsksF, Gives", Conflict, ["A", "f"]);
    // An implementation from a class answers for every abstract one.
    are_clean(&["class A : HasF(), AsksF, AsksF2"]);
}

#[test]
fn one_declaration_inherited_twice_is_no_conflict() {
    are_clean(&["class A : Gives, Shared", "class A : Shared, Gives"]);
}

#[test]
fn two_abstract_members_need_one_implementation() {
    reports("class «A» : AsksF, AsksF2", Unimplemented, ["A", "f"]);
    are_clean(&["interface A : AsksF, AsksF2"]);
}

#[test]
fn a_conflict_and_a_missing_member_are_two_errors() {
    with_types("class ««A»» : Gives, Gives2, Gen<Int>").reports(
        Check,
        [
            (Unimplemented, &["A", "take"][..]),
            (Conflict, &["A", "f"][..]),
        ],
    );
}

#[test]
fn a_delegate_implements_the_interface() {
    are_clean(&[
        "class A(d: AsksF) : AsksF by d",
        "class A(d: Asks) : Asks by d",
        "class A(d: Gives) : Gives by d, AsksF",
    ]);
    reports(
        "class «A»(d: AsksF) : AsksF by d, Gen<Int>",
        Unimplemented,
        ["A", "take"],
    );
}

#[test]
fn two_delegates_of_one_member_conflict() {
    reports(
        "class «A»(a: Gives, b: Gives2) : Gives by a, Gives2 by b",
        Conflict,
        ["A", "f"],
    );
    are_clean(&["class A(a: Gives, b: Gives2) : Gives by a, Gives2 by b { override fun f() {} }"]);
    // The own member could be the one that overrides both.
    with_types("class A(a: T1, b: T2) : T1 by a, T2 by b { fun g(s: Missing) {} }")
        .and_kotlin("interface T1 { fun g(s: String) {} }\ninterface T2 { fun g(s: String) {} }")
        .is_clean(Check);
}

#[test]
fn a_type_argument_decides_which_member_is_missing() {
    are_clean(&["class A : Gen<Int> { override fun take(t: Int) {} }"]);
    reports(
        "class «A» : Gen<Int> { fun take(t: String) {} }",
        Unimplemented,
        ["A", "take"],
    );
}

#[test]
fn what_is_not_known_is_not_claimed() {
    are_clean(&[
        "class A : AsksF, Missing",
        "class A : Gives, Gives2, Missing",
        // Could be the implementation.
        "class A : Gen<Int> { fun take(t: Missing) {} }",
    ]);
}

#[test]
fn a_java_supertype_asks_for_its_members() {
    let java = "public interface J { void run(); default void stop() {} }";
    kotlin("class «A» : J")
        .and_java(java)
        .reports(Check, [(Unimplemented, &["A", "run"][..])]);
    kotlin("class A : J { override fun run() {} }")
        .and_java(java)
        .is_clean(Check);
    kotlin("class A : K()")
        .and_java(java)
        .and_java("public class K implements J { public void run() {} }")
        .is_clean(Check);
}

#[test]
fn an_abstract_java_member_of_another_package_stays_open() {
    let java = "package p; public abstract class J { abstract void hidden(); void plain() {} }";
    kotlin("package q\nclass «A» : p.J()")
        .and_java(java)
        .reports(Check, [(Unimplemented, &["A", "hidden"][..])]);
    kotlin("package q\nabstract class A : p.J()")
        .and_java(java)
        .is_clean(Check);
    // Its implemented package-private one conflicts with nothing.
    kotlin("package q\nabstract class A : p.J(), I")
        .and_java(java)
        .and_kotlin("package q\ninterface I { fun plain() {} }")
        .is_clean(Check);
}

/// One member of a Kotlin type that a Java type maps to.
struct Mapped {
    java_type: &'static str,
    java: &'static str,
    kotlin_type: &'static str,
    kotlin: &'static str,
}

const fn mapped(
    java_type: &'static str,
    java: &'static str,
    kotlin_type: &'static str,
    kotlin: &'static str,
) -> Mapped {
    Mapped {
        java_type,
        java,
        kotlin_type,
        kotlin,
    }
}

/// The members kotlinc shows under another name, with their types left out.
const MAPPED: [Mapped; 15] = [
    mapped(
        "java.util.Collection",
        "size()",
        "kotlin.collections.MutableCollection",
        "val size",
    ),
    mapped(
        "java.util.Map",
        "keySet()",
        "kotlin.collections.MutableMap",
        "val keys",
    ),
    mapped(
        "java.util.Map",
        "values()",
        "kotlin.collections.MutableMap",
        "val values",
    ),
    mapped(
        "java.util.Map",
        "entrySet()",
        "kotlin.collections.MutableMap",
        "val entries",
    ),
    mapped(
        "java.util.List",
        "remove(int i)",
        "kotlin.collections.MutableList",
        "fun removeAt(i: Int)",
    ),
    mapped(
        "java.lang.CharSequence",
        "length()",
        "kotlin.CharSequence",
        "val length",
    ),
    mapped(
        "java.lang.CharSequence",
        "charAt(int i)",
        "kotlin.CharSequence",
        "fun get(i: Int)",
    ),
    mapped(
        "java.lang.Number",
        "byteValue()",
        "kotlin.Number",
        "fun toByte()",
    ),
    mapped(
        "java.lang.Number",
        "shortValue()",
        "kotlin.Number",
        "fun toShort()",
    ),
    mapped(
        "java.lang.Number",
        "intValue()",
        "kotlin.Number",
        "fun toInt()",
    ),
    mapped(
        "java.lang.Number",
        "longValue()",
        "kotlin.Number",
        "fun toLong()",
    ),
    mapped(
        "java.lang.Number",
        "floatValue()",
        "kotlin.Number",
        "fun toFloat()",
    ),
    mapped(
        "java.lang.Number",
        "doubleValue()",
        "kotlin.Number",
        "fun toDouble()",
    ),
    mapped(
        "java.lang.Throwable",
        "getMessage()",
        "kotlin.Throwable",
        "val message",
    ),
    mapped(
        "java.lang.Throwable",
        "getCause()",
        "kotlin.Throwable",
        "val cause",
    ),
];

#[test]
fn a_kotlin_member_implements_the_java_method_it_stands_for() {
    for case in &MAPPED {
        let name = case.java.split('(').next().expect("a method name");
        let (java_package, java_type) = case.java_type.rsplit_once('.').expect("a package");
        let (package, kotlin_type) = case.kotlin_type.rsplit_once('.').expect("a package");
        let with_class = |source: &str| {
            kotlin(source)
                .and_java(&format!(
                    "package {java_package};
                     public abstract class {java_type} {{ public abstract int {}; }}",
                    case.java
                ))
                .and_kotlin(&format!(
                    "package {package}
                     abstract class {kotlin_type} {{ abstract {}: Int }}",
                    case.kotlin
                ))
                .and_java(&format!(
                    "package p;
                     public abstract class J extends {} {{ public abstract int {}; }}",
                    case.java_type, case.java
                ))
        };
        let body = if case.kotlin.starts_with("val") {
            "get() = 1"
        } else {
            "= 1"
        };
        with_class(&format!(
            "class A : p.J() {{ override {}: Int {body} }}",
            case.kotlin
        ))
        .is_clean(Check);
        with_class("class «A» : p.J()").reports(Check, [(Unimplemented, &["A", name][..])]);
    }
}

#[test]
fn a_kotlin_entry_property_implements_the_java_accessor_it_stands_for() {
    let with_class = |source: &str| {
        kotlin(source)
            .and_java(
                "package java.util;
                 public interface Map {
                     interface Entry { int getKey(); int getValue(); }
                 }",
            )
            .and_kotlin(
                "package kotlin.collections
                 interface MutableMap {
                     interface MutableEntry { val key: Int; val value: Int }
                 }",
            )
            .and_java(
                "package p;
                 public abstract class J implements java.util.Map.Entry {
                     public abstract int getKey();
                     public abstract int getValue();
                 }",
            )
    };
    let key = "override val key: Int get() = 1";
    let value = "override val value: Int get() = 1";
    with_class(&format!("class A : p.J() {{ {key}; {value} }}")).is_clean(Check);
    with_class(&format!("class «A» : p.J() {{ {key} }}"))
        .reports(Check, [(Unimplemented, &["A", "getValue"][..])]);
    with_class(&format!("class «A» : p.J() {{ {value} }}"))
        .reports(Check, [(Unimplemented, &["A", "getKey"][..])]);
}

#[test]
fn a_kotlin_property_stands_for_no_method_of_an_unrelated_java_type() {
    let java = "public interface J { int size(); }";
    kotlin("class «A» : J { val size: Int = 0 }")
        .and_java(java)
        .reports(Check, [(Unimplemented, &["A", "size"][..])]);
    kotlin("class A : J { override fun size(): Int = 0 }")
        .and_java(java)
        .is_clean(Check);
}

#[test]
fn a_kotlin_supertype_edit_is_seen_through_the_table() {
    let source = "class A : S";
    let (mut db, file) = kotlin(source).and_kotlin("interface S").open();
    let other = db
        .db()
        .lookup_file(vlie_salsa::FileId::new(1))
        .expect("the second file");
    let missing = |name: &str| vec![(Unimplemented, 6, 7, vec!["A".to_owned(), name.to_owned()])];
    for (supertype, expected) in [
        ("interface S", vec![]),
        ("interface S { fun f() }", missing("f")),
        ("interface S { fun f() {} }", vec![]),
        ("interface T { fun g() }\ninterface S : T", missing("g")),
        ("interface T { fun g() {} }\ninterface S : T", vec![]),
    ] {
        db.set_file_text(other, supertype);
        let reports = crate::case::reported(&db, file, Check);
        assert_eq!(reports, expected, "{supertype}");
    }
}

#[test]
fn a_supertype_edit_that_changes_no_member_reads_the_table_from_its_memo() {
    let logs = std::sync::Arc::new(parking_lot::Mutex::new(None));
    let mut db = vlie_salsa::TestDb::with_logs(logs.clone());
    let (file, _) = db.add_kotlin("class A : S");
    let (other, _) = db.add_kotlin("interface S { fun f() { val x = 1 } }");
    db.seal_workspace();
    let tables = |db: &vlie_salsa::TestDb| {
        *logs.lock() = Some(Vec::new());
        let reports = crate::case::reported(db, file, Check);
        let ran = logs.lock().take().unwrap_or_default();
        let built = ran.iter().filter(|q| q.contains("build_table")).count();
        (reports.len(), built)
    };
    assert_eq!(tables(&db), (0, 1));
    assert_eq!(tables(&db), (0, 0));
    db.set_file_text(other, "interface S { fun f() { val x = 2 } }");
    assert_eq!(tables(&db), (0, 0));
    db.set_file_text(other, "interface S { fun f() }");
    assert_eq!(tables(&db), (1, 1));
}

#[test]
fn a_deep_hierarchy_leaves_its_first_member_open() {
    let depth = 60;
    let chain: String = (0..depth)
        .map(|i| format!("abstract class C{i} : C{}()\n", i + 1))
        .collect();
    let source = format!("{chain}abstract class C{depth} {{ abstract fun f() }}");
    kotlin("class «A» : C0()")
        .and_kotlin(&source)
        .reports(Check, [(Unimplemented, &["A", "f"][..])]);
    kotlin("class A : C0() { override fun f() {} }")
        .and_kotlin(&source)
        .is_clean(Check);
}
