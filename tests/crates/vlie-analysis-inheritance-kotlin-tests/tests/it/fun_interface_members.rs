// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The abstract methods of a `fun interface` that has supertypes.

use inheritance::KotlinFunInterfaceInheritedMembersCheck as Check;
use vlie_analysis_inheritance_kotlin::semantic::inheritance;
use vlie_diagnostics::DiagnosticKind::KFunInterfaceInvalidMembers as Invalid;

use crate::case::{Case, kotlin};

const SUPERTYPES: &str = "interface Empty
    interface One { fun one() }
    interface Same { fun one() }
    interface Uno { fun uno() }
    interface OneOfInt { fun one(i: Int) }
    interface Done : One { override fun one() {} }
    interface Default { fun other() {} }
    interface Prop { val p: Int }
    interface Gen<T> { fun take(t: T) }
    interface OfAny { override fun toString(): String }";

fn with_supertypes(source: &str) -> Case {
    kotlin(source).and_kotlin(SUPERTYPES)
}

#[track_caller]
fn reports(source: &str) {
    with_supertypes(source).reports(Check, [(Invalid, &[][..])]);
}

#[track_caller]
fn are_clean(sources: &[&str]) {
    for source in sources {
        with_supertypes(source).is_clean(Check);
    }
}

#[test]
fn exactly_one_abstract_method_is_left_after_inheritance() {
    are_clean(&[
        "fun interface F : One",
        "fun interface F : Empty { fun f() }",
        "fun interface F : One, Default",
        "fun interface F : Done { fun f() }",
        "fun interface F : Done { override fun one() }",
    ]);
}

#[test]
fn an_inherited_method_beside_an_own_one_is_too_many() {
    reports("fun interface «F» : One { fun f() }");
    reports("fun interface «F» : One, Uno");
    reports("fun interface «F» : One { fun one(i: String) }");
    reports("fun interface «F» : One, OneOfInt");
}

#[test]
fn none_is_too_few() {
    reports("fun interface «F» : Empty");
    reports("fun interface «F» : Done");
    reports("fun interface «F» : One { override fun one() {} }");
    reports("fun interface «F» : Default");
}

#[test]
fn one_signature_from_two_supertypes_is_one_method() {
    are_clean(&[
        "fun interface F : One, Same",
        "fun interface F : One { override fun one() }",
        "interface Ints : Gen<Int>
         fun interface F : Ints { override fun take(t: Int) }",
    ]);
    reports("fun interface «F» : Gen<Int> { fun take(t: String) }");
}

#[test]
fn a_property_is_not_counted() {
    // An abstract property is an error of its own.
    are_clean(&[
        "fun interface F : Prop { fun f() }",
        "fun interface F : Prop, One",
    ]);
    reports("fun interface «F» : Prop");
}

#[test]
fn a_kotlin_interface_asks_again_for_a_method_of_any() {
    are_clean(&["fun interface F : OfAny"]);
    reports("fun interface «F» : OfAny, One");
}

#[test]
fn a_java_interface_that_restates_a_method_of_object_adds_none() {
    let java = "public interface J { void run(); String toString(); boolean equals(Object o); }";
    let object = "package java.lang; public class Object {}";
    let string = "package java.lang; public final class String {}";
    with_supertypes("fun interface F : J")
        .and_java(java)
        .and_java(object)
        .and_java(string)
        .is_clean(Check);
    with_supertypes("fun interface «F» : J { fun f() }")
        .and_java(java)
        .and_java(object)
        .and_java(string)
        .reports(Check, [(Invalid, &[][..])]);
}

#[test]
fn what_cannot_be_counted_is_left_alone() {
    are_clean(&[
        "fun interface F : Missing",
        "fun interface F : One, Missing",
        "fun interface F : OneOfInt { fun one(x: Missing) }",
        "fun interface F : Gen<Missing> { fun take(t: Int) }",
    ]);
}

#[test]
fn the_syntax_check_owns_what_the_interface_shows_by_itself() {
    are_clean(&[
        // No supertypes.
        "fun interface F",
        "fun interface F { fun f(); fun g() }",
        "fun interface F : { }",
        // Two abstract methods in its own body.
        "fun interface F : One { fun f(); fun g() }",
    ]);
}

#[test]
fn only_a_fun_interface_is_checked() {
    are_clean(&[
        "interface F : One, Uno",
        "abstract class F : One, Uno",
        "class F : Empty",
        "fun interface : One, Uno",
    ]);
}
