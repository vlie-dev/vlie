// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Classes that are their own supertypes.

use vlie_analysis_inheritance_kotlin::semantic::inheritance::KotlinCyclicInheritanceCheck as Check;
use vlie_diagnostics::DiagnosticKind::KCyclicInheritance as Cyclic;

use crate::case::{kotlin, reported};

#[track_caller]
fn reports(source: &str) {
    kotlin(source).reports_marked(Check, Cyclic);
}

#[track_caller]
fn is_clean(source: &str) {
    kotlin(source).is_clean(Check);
}

#[test]
fn every_class_of_a_cycle_is_reported_at_its_name() {
    reports("open class «A» : A()");
    reports("open class «A» : B()\nopen class «B» : A()");
    reports("open class «A» : B()\nopen class «B» : C()\nopen class «C» : A()");
    reports("interface «A» : B\ninterface «B» : A");
}

#[test]
fn a_class_that_only_leads_into_a_cycle_is_not_part_of_it() {
    reports("open class «A» : B()\nopen class «B» : A()\nclass C : A()");
}

#[test]
fn a_shared_supertype_is_no_cycle() {
    is_clean(
        "interface Top
         interface Left : Top
         interface Right : Top
         class Bottom : Left, Right",
    );
    is_clean("open class A : B()\nopen class B");
}

#[test]
fn an_object_or_a_nested_class_can_close_a_cycle() {
    reports("interface «A» : O\nobject «O» : A");
    reports("open class Outer { open class «A» : Outer.B(); open class «B» : A() }");
}

#[test]
fn a_cycle_through_type_arguments_is_legal() {
    is_clean("interface Box<T>\nclass A : Box<A>");
    is_clean("abstract class A : Comparable<A>");
}

#[test]
fn an_unresolved_supertype_ends_its_branch() {
    is_clean("open class A : Missing()");
    // The other branch is still followed.
    reports("open class «A» : Missing, B()\nopen class «B» : A()");
}

#[test]
fn a_class_without_a_name_or_supertype_is_passed_over() {
    is_clean("class : A()\nopen class A");
    is_clean("class A {}");
}

#[test]
fn a_cycle_crosses_files_and_languages() {
    kotlin("open class «A» : B()")
        .and_kotlin("open class B : A()")
        .reports_marked(Check, Cyclic);
    kotlin("open class «A» : J()")
        .and_java("public class J extends A {}")
        .reports_marked(Check, Cyclic);
    kotlin("open class A : J()")
        .and_java("public class J {}")
        .is_clean(Check);
}

#[test]
fn a_type_alias_does_not_hide_a_cycle() {
    reports("typealias Alias = B\nopen class «A» : Alias()\nopen class «B» : A()");
}

#[test]
fn a_supertype_edit_in_another_file_opens_and_closes_the_cycle() {
    let case = kotlin("open class «A» : B()").and_kotlin("open class B : A()");
    let (mut db, file) = case.open();
    let other = db
        .db()
        .lookup_file(vlie_salsa::FileId::new(1))
        .expect("the second file");
    let cycle = [(Cyclic, 11, 12, vec!["A".to_owned()])];
    assert_eq!(reported(&db, file, Check), cycle);
    db.set_file_text(other, "open class B");
    assert_eq!(reported(&db, file, Check), []);
    db.set_file_text(other, "interface I\nopen class B : I, A()");
    assert_eq!(reported(&db, file, Check), cycle);
}

#[test]
fn a_deep_hierarchy_is_walked_to_its_top() {
    let chain = |last: &str| {
        let links: String = (0..40)
            .map(|i| format!("open class C{i} : C{}()\n", i + 1))
            .collect();
        format!("{links}open class C40{last}")
    };
    // Only the first class is checked, which is enough to walk the chain.
    kotlin("open class A : C0()")
        .and_kotlin(&chain(""))
        .is_clean(Check);
    kotlin("open class «A» : C0()")
        .and_kotlin(&chain(" : A()"))
        .reports_marked(Check, Cyclic);
}
