// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What an `override` member has to match in the members it overrides.

use vlie_analysis_inheritance_kotlin::semantic::inheritance::KotlinOverrideRulesCheck as Check;
use vlie_diagnostics::DiagnosticKind::{
    self, KNothingToOverride as Nothing, KOverridePropertyTypeMismatch as PropertyType,
    KOverrideReturnTypeMismatch as ReturnType, KOverridingFinalMember as FinalMember,
    KSuspendOverrideMismatch as Suspend, KVarOverriddenByVal as ValOverVar,
};

use crate::case::{Case, kotlin};

fn with_base(source: &str) -> Case {
    kotlin(source).and_kotlin(
        "open class B {
             open fun f(): Number = 1
             open fun unit() {}
             open fun one(i: Int) {}
             open suspend fun s() {}
             fun locked() {}
             val lockedP = 1
             open val v: Number = 1
             open var w: Number = 1
         }
         interface I { fun i(): Any; val p: Any }
         open class Gen<T> { open fun take(t: T) {}; open fun give(): T? = null }",
    )
}

/// `member`, in a class that extends `B`, has one mark, where `kind` is
/// reported with `args`.
#[track_caller]
fn reports(member: &str, kind: DiagnosticKind, args: &[&str]) {
    with_base(&format!("class A : B() {{ {member} }}")).reports(Check, [(kind, args)]);
}

#[track_caller]
fn are_clean(members: &[&str]) {
    for member in members {
        with_base(&format!("class A : B() {{ {member} }}")).is_clean(Check);
    }
}

#[test]
fn a_member_that_matches_is_legal() {
    are_clean(&[
        "override fun f(): Number = 2",
        "override fun f(): Int = 2",
        "override fun unit() {}",
        "override fun one(i: Int) {}",
        "override suspend fun s() {}",
        "override val v: Int = 2",
        "override var v: Int = 2",
        "override var w: Number = 2",
    ]);
}

#[test]
fn an_override_needs_a_member_of_its_signature() {
    reports("override fun «missing»() {}", Nothing, &["missing"]);
    reports("override val «missing»: Int = 1", Nothing, &["missing"]);
    reports("override fun «one»(i: String) {}", Nothing, &["one"]);
    reports("override fun «one»(i: Int, j: Int) {}", Nothing, &["one"]);
    reports("override fun Int.«one»(i: Int) {}", Nothing, &["one"]);
    // A property is no function.
    reports("override val «unit»: Int = 1", Nothing, &["unit"]);
    reports("override fun «v»(): Number = 1", Nothing, &["v"]);
}

#[test]
fn a_member_without_override_claims_nothing() {
    are_clean(&["fun missing() {}", "fun one(i: String) {}", "val own = 1"]);
}

#[test]
fn a_class_without_written_supertypes_still_extends_any() {
    kotlin("class A { override fun «missing»() {} }").reports_marked(Check, Nothing);
    kotlin("class A { override val «missing» = 1 }").reports_marked(Check, Nothing);
    kotlin(
        "class A {
             override fun toString(): String = \"\"
             override fun hashCode(): Int = 1
             override fun equals(other: Any?): Boolean = true
         }",
    )
    .is_clean(Check);
    kotlin("class A { override fun «equals»(other: A): Boolean = true }")
        .reports_marked(Check, Nothing);
    kotlin("class A { fun f() {} }\nobject B\nclass C").is_clean(Check);
}

#[test]
fn a_private_member_is_not_overridden() {
    kotlin("class A : S() { override fun «hidden»() {} }")
        .and_kotlin("open class S { private fun hidden() {} }")
        .reports_marked(Check, Nothing);
}

#[test]
fn a_final_member_is_not_overridden() {
    reports("override fun «locked»() {}", FinalMember, &["locked", "B"]);
    reports("override val «lockedP» = 1", FinalMember, &["lockedP", "B"]);
    // The nearest declaration decides, with the class that made it final.
    kotlin("class A : M() { override fun «f»(): Int = 1 }")
        .and_kotlin(
            "open class T { open fun f(): Int = 1 }
             open class M : T() { final override fun f(): Int = 2 }",
        )
        .reports(Check, [(FinalMember, &["f", "M"][..])]);
}

#[test]
fn a_final_member_is_found_behind_an_open_one() {
    kotlin("class A : O, S() { override fun «f»() {} }")
        .and_kotlin("interface O { fun f() }\nopen class S { fun f() {} }")
        .reports(Check, [(FinalMember, &["f", "S"][..])]);
}

#[test]
fn a_return_type_narrows_or_stays() {
    reports("override fun «f»(): Any = 1", ReturnType, &["f"]);
    reports("override fun «f»(): String = \"\"", ReturnType, &["f"]);
    reports("override fun «f»(): Int? = 1", ReturnType, &["f"]);
    reports("override fun «unit»(): Int = 1", ReturnType, &["unit"]);
}

#[test]
fn a_property_type_narrows_unless_both_are_var() {
    reports("override val «v»: Any = 1", PropertyType, &["v"]);
    reports("override val «v»: String = \"\"", PropertyType, &["v"]);
    // Writing a wider value through the supertype would break a narrower one.
    reports("override var «w»: Int = 1", PropertyType, &["w"]);
    reports("override var «w»: Any = 1", PropertyType, &["w"]);
}

#[test]
fn a_val_does_not_override_a_var() {
    reports("override val «w»: Number = 1", ValOverVar, &["w"]);
    with_base("class A(override val «w»: Number) : B()").reports_marked(Check, ValOverVar);
    // A wrong type is reported beside it.
    with_base("class A : B() { override val ««w»»: Any = 1 }").reports(
        Check,
        [(PropertyType, &["w"][..]), (ValOverVar, &["w"][..])],
    );
}

#[test]
fn suspend_is_part_of_the_contract() {
    reports("override fun «s»() {}", Suspend, &["s"]);
    reports("override suspend fun «unit»() {}", Suspend, &["unit"]);
    with_base("class A : B() { override suspend fun ««f»»(): Any = 1 }")
        .reports(Check, [(ReturnType, &["f"][..]), (Suspend, &["f"][..])]);
}

#[test]
fn every_overridden_member_is_compared() {
    let case = |types: [&str; 2], own: &str| {
        kotlin(&format!("abstract class A : L, R {{ {own} }}")).and_kotlin(&format!(
            "interface L {{ fun f(): {}; val p: {0} }}
             interface R {{ fun f(): {}; val p: {1} }}",
            types[0], types[1]
        ))
    };
    for types in [["Any", "Int"], ["Int", "Any"]] {
        case(types, "abstract override fun f(): Int").is_clean(Check);
        case(types, "abstract override fun «f»(): Number").reports_marked(Check, ReturnType);
        case(types, "abstract override val «p»: Number").reports_marked(Check, PropertyType);
    }
}

#[test]
fn a_type_argument_is_part_of_the_signature() {
    let case = |member: &str| with_base(&format!("class A : Gen<String>() {{ {member} }}"));
    case("override fun take(t: String) {}").is_clean(Check);
    case("override fun give(): String = \"\"").is_clean(Check);
    case("override fun «take»(t: Int) {}").reports_marked(Check, Nothing);
    case("override fun «give»(): Int = 1").reports_marked(Check, ReturnType);
}

#[test]
fn a_type_that_does_not_resolve_is_not_compared() {
    are_clean(&[
        "override fun f(): Missing = TODO()",
        "override val v: Missing = TODO()",
        "override fun one(i: Missing) {}",
        // Inferred, which the table doesn't know.
        "override fun f() = TODO()",
    ]);
}

#[test]
fn an_unresolved_supertype_could_declare_the_member() {
    with_base("class A : B(), Missing { override fun missing() {} }").is_clean(Check);
    // Nor is it known that the final member is what the class overrides.
    with_base("class A : B(), Missing { override fun locked() {} }").is_clean(Check);
    // A type stays wrong whatever else is declared.
    with_base("class A : B(), Missing { override fun «f»(): String = \"\" }")
        .reports_marked(Check, ReturnType);
}

#[test]
fn an_object_and_a_nested_class_follow_the_same_rules() {
    with_base("object A : B() { override fun «missing»() {} }").reports_marked(Check, Nothing);
    with_base("class O { companion object : B() { override fun «missing»() {} } }")
        .reports_marked(Check, Nothing);
    with_base("class O { class A : B() { override fun «locked»() {} } }")
        .reports(Check, [(FinalMember, &["locked", "B"][..])]);
    with_base("interface A : I { override fun «missing»() }").reports_marked(Check, Nothing);
}

#[test]
fn each_member_is_reported_at_its_own_name() {
    with_base(
        "class A : B() {
             override fun «one»(i: Int, j: Int) {}
             override fun one(i: Int) {}
             override fun «one»(i: String) {}
         }",
    )
    .reports_marked(Check, Nothing);
}

#[test]
fn a_member_without_a_name_is_passed_over() {
    are_clean(&["override fun () {}", "override val : Int = 1"]);
}

#[test]
fn a_package_private_java_member_is_not_visible_elsewhere() {
    let java = "package p; public class J { void near() {} public final void locked() {} }";
    kotlin("package q\nclass A : p.J() { override fun «near»() {} }")
        .and_java(java)
        .reports_marked(Check, Nothing);
    kotlin("package p\nclass A : J() { override fun near() {} }")
        .and_java(java)
        .is_clean(Check);
    kotlin("package q\nclass A : p.J() { override fun «locked»() {} }")
        .and_java(java)
        .reports(Check, [(FinalMember, &["locked", "J"][..])]);
}
