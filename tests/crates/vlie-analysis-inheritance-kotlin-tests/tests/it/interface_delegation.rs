// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a `by` clause in a supertype list can delegate to, and where.

use vlie_analysis_inheritance_kotlin::semantic::inheritance::KotlinSupertypeListCheck as Check;
use vlie_diagnostics::DiagnosticKind::{
    self, KDelegationInExpectClass as InExpect, KDelegationInInterface as InInterface,
    KDelegationNotToInterface as NotToInterface, KFinalSupertype as Final,
    KManyClassesInSupertypeList as ManyClasses, KNullableSupertype as Nullable,
    KSingletonInSupertype as Singleton, KSupertypeAppearsTwice as Twice,
    KSupertypeNotAClassOrInterface as NotAClass,
};

use crate::case::{Case, kotlin};

fn with_types(source: &str) -> Case {
    kotlin(source).and_kotlin(
        "interface I
         interface J
         interface Gen<T>
         open class Open
         class Fin
         object Obj : I
         class Arg",
    )
}

#[track_caller]
fn reports(source: &str, kind: DiagnosticKind, name: &str) {
    with_types(source).reports(Check, [(kind, &[name][..])]);
}

#[track_caller]
fn are_clean(sources: &[&str]) {
    for source in sources {
        with_types(source).is_clean(Check);
    }
}

#[test]
fn an_interface_can_be_delegated() {
    are_clean(&[
        "class A(i: I) : I by i",
        "class A(i: I, j: J) : I by i, J by j",
        "class A(g: Gen<Arg>) : Gen<Arg> by g",
        "object A : I by Obj",
        "class A(i: I) : Open(), I by i",
    ]);
    kotlin("class A(k: K) : K by k")
        .and_java("public interface K {}")
        .is_clean(Check);
}

#[test]
fn a_class_cannot_be_delegated() {
    reports("class A(o: Open) : «Open» by o", NotToInterface, "Open");
    kotlin("class A(k: K) : «K» by k")
        .and_java("public class K {}")
        .reports_marked(Check, NotToInterface);
}

#[test]
fn a_delegated_class_still_breaks_the_rules_of_a_supertype() {
    // kotlinc reports both.
    with_types("class A(f: Fin) : ««Fin»» by f").reports(
        Check,
        [(Final, &["Fin"][..]), (NotToInterface, &["Fin"][..])],
    );
    with_types("class A : ««Obj»» by Obj").reports(
        Check,
        [(NotToInterface, &["Obj"][..]), (Singleton, &["Obj"][..])],
    );
    with_types("class A(o: Open) : Open(), «««Open»»» by o").reports(
        Check,
        [
            (ManyClasses, &["Open"][..]),
            (NotToInterface, &["Open"]),
            (Twice, &["Open"]),
        ],
    );
    reports("class A(i: I) : «I?» by i", Nullable, "I?");
}

#[test]
fn an_interface_delegates_nothing() {
    reports("interface A : «I» by Obj", InInterface, "I");
    reports("interface A : «Gen<Arg>» by x", InInterface, "Gen");
    // Also of a type that doesn't resolve.
    reports("interface A : «Missing» by x", InInterface, "Missing");
    with_types("interface A : «I» by Obj, «J» by x").reports_marked(Check, InInterface);
    are_clean(&["interface A : I, J"]);
}

/// `source` has two marks around one type, where `kinds` are reported with
/// `name`.
#[track_caller]
fn reports_both(source: &str, kinds: [DiagnosticKind; 2], name: &str) {
    with_types(source).reports(
        Check,
        kinds
            .map(|kind| (kind, [name]))
            .each_ref()
            .map(|(kind, name)| (*kind, &name[..])),
    );
}

#[test]
fn a_type_delegated_where_nothing_is_breaks_its_own_rules_too() {
    for (header, misplaced) in [("interface", InInterface), ("expect class", InExpect)] {
        let case = |rest: &str| format!("{header} {rest}");
        with_types(&case("A : «««Fin»»» by x")).reports(
            Check,
            [
                (misplaced, &["Fin"][..]),
                (Final, &["Fin"]),
                (NotToInterface, &["Fin"]),
            ],
        );
        reports_both(
            &case("A : ««Open»» by x"),
            [misplaced, NotToInterface],
            "Open",
        );
        reports_both(&case("A<T> : ««T»» by x"), [misplaced, NotAClass], "T");
        with_types(&case("A : «I» by x, «I»"))
            .reports(Check, [(misplaced, &["I"][..]), (Twice, &["I"][..])]);
        with_types(&case("A : ««I?»» by x"))
            .reports(Check, [(misplaced, &["I"][..]), (Nullable, &["I?"][..])]);
    }
}

#[test]
fn an_expect_class_delegates_nothing() {
    reports("expect class A : «I» by Obj", InExpect, "I");
    reports("expect object A : «I» by Obj", InExpect, "I");
    reports("expect class O { class A : «I» by Obj }", InExpect, "I");
    are_clean(&["actual class A : I by Obj", "expect class A : I"]);
}

#[test]
fn an_expect_interface_breaks_both_rules() {
    with_types("expect interface A : ««I»» by Obj")
        .reports(Check, [(InInterface, &["I"][..]), (InExpect, &["I"][..])]);
}

#[test]
fn a_function_type_is_named_by_its_text() {
    reports("interface A : «() -> Unit» by x", InInterface, "() -> Unit");
    are_clean(&["class A(f: () -> Unit) : () -> Unit by f"]);
}

#[test]
fn a_supertype_named_by_is_not_a_delegation() {
    are_clean(&["open class by\nclass A : by()"]);
}
