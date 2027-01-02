// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A declaration that names a type less visible than itself: the verdicts of
//! kotlinc's `EXPOSED_*` family.

use vlie_analysis_declarations_kotlin::semantic::visibility::KotlinExposedVisibilityCheck;
use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::TestDb;

use crate::marked::{Expected, Fixture, reports_of};

/// The types the sources name. `Hidden` and its file mates are declared in
/// the source itself, where a private one is visible.
const TYPES: &str = "private open class Hidden
private interface HI
internal open class Mod
internal interface MI
open class Pub
interface Face
class Box<T>\n";

/// The declaration, the position and the type of a report.
type Exposed<'a> = (&'a str, &'a str, &'a str);

/// Assert that each source, with the types above it, gives the listed reports
/// at its marks.
#[track_caller]
fn exposed(cases: &[(&str, &[Exposed<'_>])]) {
    for (source, reports) in cases {
        let args: Vec<[&str; 3]> = reports.iter().map(|&(d, p, t)| [d, p, t]).collect();
        let expected: Vec<Expected<'_>> = args
            .iter()
            .map(|args| (DiagnosticKind::KExposedVisibility, &args[..]))
            .collect();
        Fixture::new(|| Box::new(KotlinExposedVisibilityCheck))
            .reports(&format!("{TYPES}{source}"), &expected);
    }
}

#[test]
fn every_type_of_a_function_header_is_compared() {
    exposed(&[
        ("fun f(): «Hidden»? = null", &[("f", "return", "Hidden")]),
        ("fun f(x: «Hidden») {}", &[("f", "parameter", "Hidden")]),
        (
            "fun f(vararg xs: «Hidden») {}",
            &[("f", "parameter", "Hidden")],
        ),
        ("fun «Hidden».f() {}", &[("f", "receiver", "Hidden")]),
        (
            "fun <T : «Hidden»> f(x: T) {}",
            &[("f", "type-parameter bound", "Hidden")],
        ),
        (
            "fun «Hidden».f(x: «Mod»): «Hidden»? = null",
            &[
                ("f", "receiver", "Hidden"),
                ("f", "parameter", "Mod"),
                ("f", "return", "Hidden"),
            ],
        ),
        (
            "fun `a b`(x: «Hidden») {}",
            &[("a b", "parameter", "Hidden")],
        ),
        ("fun f(x: Pub): Pub = x", &[]),
        ("fun f(x: Any = Hidden()) {}", &[]),
        // The type of the expression body isn't written.
        ("fun f() { val x: Hidden? = null }", &[]),
        ("fun f(x: Gone): Gone = x", &[]),
    ]);
}

#[test]
fn every_type_of_a_property_header_is_compared() {
    exposed(&[
        ("val x: «Hidden»? = null", &[("x", "property", "Hidden")]),
        (
            "var x: «Mod»? = null\n  private set",
            &[("x", "property", "Mod")],
        ),
        (
            "val «Hidden».x: Pub get() = Pub()",
            &[("x", "receiver", "Hidden")],
        ),
        (
            "val <T : «Hidden»> Box<T>.x: Pub get() = Pub()",
            &[("x", "type-parameter bound", "Hidden")],
        ),
        ("val x: Pub = Pub()", &[]),
        ("val x = object { val y: Hidden? = null }", &[]),
    ]);
}

/// `where` writes a bound of a type parameter as the parameter list does.
#[test]
fn a_bound_of_a_where_clause_is_compared() {
    exposed(&[
        (
            "fun <T> f(x: T) where T : «Hidden» {}",
            &[("f", "type-parameter bound", "Hidden")],
        ),
        (
            "fun <T> f(x: T) where T : Pub, T : «HI» {}",
            &[("f", "type-parameter bound", "HI")],
        ),
        (
            "val <T> T.x: Pub where T : «Hidden» get() = Pub()",
            &[("x", "type-parameter bound", "Hidden")],
        ),
        (
            "class C<T> where T : «Hidden»",
            &[("C", "type-parameter bound", "Hidden")],
        ),
        (
            "interface C<T> where T : Box<«Mod»>",
            &[("C", "type-parameter bound", "Mod")],
        ),
        ("internal class C<T> where T : Mod", &[]),
        ("private fun <T> f(x: T) where T : Hidden {}", &[]),
        ("fun <T> f(x: T) where T : Face {}", &[]),
    ]);
}

#[test]
fn a_context_parameter_is_a_parameter() {
    exposed(&[
        (
            "context(c: «Hidden») fun f() {}",
            &[("f", "parameter", "Hidden")],
        ),
        (
            "context(a: Pub, c: «Hidden») val x: Pub get() = a",
            &[("x", "parameter", "Hidden")],
        ),
        ("context(c: Pub) fun f() {}", &[]),
        ("context(c: Hidden) private fun f() {}", &[]),
        ("context(c: Mod) internal fun f() {}", &[]),
    ]);
}

/// A class exposes the class it extends and an interface the ones it extends.
/// A class may implement a less visible interface.
#[test]
fn a_supertype_of_the_same_kind_is_exposed() {
    exposed(&[
        ("class C : «Hidden»()", &[("C", "supertype", "Hidden")]),
        ("class C : «Mod»()", &[("C", "supertype", "Mod")]),
        ("class C : HI", &[]),
        ("class C : Pub(), HI", &[]),
        ("interface I : «HI»", &[("I", "supertype", "HI")]),
        ("interface I : «MI», Face", &[("I", "supertype", "MI")]),
        ("object O : «Hidden»()", &[("O", "supertype", "Hidden")]),
        ("object O : HI", &[]),
        ("enum class E : HI { A }", &[]),
        ("internal class C : Mod()", &[]),
        ("private class C : Hidden()", &[]),
        (
            "class C<T : «Hidden»>",
            &[("C", "type-parameter bound", "Hidden")],
        ),
        (
            "class C(x: «HI») : HI by x",
            &[("C", "constructor parameter", "HI")],
        ),
        ("class C : Gone()", &[]),
        (
            "class C { companion object : «Hidden»() }",
            &[("<anonymous>", "supertype", "Hidden")],
        ),
    ]);
}

/// The names in a type are compared one by one, in any nesting.
#[test]
fn each_name_in_a_type_is_compared() {
    exposed(&[
        (
            "fun f(x: Box<«Hidden»>) {}",
            &[("f", "parameter", "Hidden")],
        ),
        (
            "fun f(x: Box<in «Hidden»>) {}",
            &[("f", "parameter", "Hidden")],
        ),
        ("fun f(x: Box<*>) {}", &[]),
        (
            "fun f(x: Box<Box<«Hidden»>>?) {}",
            &[("f", "parameter", "Hidden")],
        ),
        (
            "fun f(x: («Hidden») -> «Mod») {}",
            &[("f", "parameter", "Hidden"), ("f", "parameter", "Mod")],
        ),
        (
            "fun f(x: «Hidden».(a: «Mod») -> Pub) {}",
            &[("f", "parameter", "Hidden"), ("f", "parameter", "Mod")],
        ),
        ("fun f(x: («Hidden»)?) {}", &[("f", "parameter", "Hidden")]),
        // An annotation's argument is no part of the type.
        (
            "annotation class T(val x: Any)\nfun f(x: @T(Hidden::class) Pub) {}",
            &[],
        ),
    ]);
}

#[test]
fn a_typealias_exposes_what_it_expands_to() {
    exposed(&[
        ("typealias A = «Hidden»", &[("A", "expanded", "Hidden")]),
        (
            "typealias A = Box<«Hidden»>",
            &[("A", "expanded", "Hidden")],
        ),
        ("private typealias A = Hidden", &[]),
        ("internal typealias A = Mod", &[]),
        ("typealias A<T> = Box<T>", &[]),
    ]);
}

/// The alias's own visibility says nothing, and what it stands for everything.
#[test]
fn a_type_written_by_an_alias_is_compared_by_its_expansion() {
    exposed(&[
        ("private typealias A = Pub\nfun f(x: A) {}", &[]),
        (
            "private typealias A = Hidden\nfun f(x: «A») {}",
            &[("f", "parameter", "A")],
        ),
        (
            "private typealias A = Box<Hidden>\nfun f(x: «A») {}",
            &[("f", "parameter", "Hidden")],
        ),
        (
            "private typealias A = Box<Box<out Hidden>>\nfun f(x: «A») {}",
            &[("f", "parameter", "Hidden")],
        ),
        (
            "private typealias A = Box<in Mod>\nfun f(x: «A») {}",
            &[("f", "parameter", "Mod")],
        ),
        ("private typealias A = Box<*>\nfun f(x: A) {}", &[]),
        ("private typealias A = Box<Pub>\nfun f(x: A) {}", &[]),
        (
            "private typealias A = Box<Hidden>\nprivate fun f(x: A) {}",
            &[],
        ),
        (
            "private typealias A = Box<Hidden>\ninternal fun f(x: «A») {}",
            &[("f", "parameter", "Hidden")],
        ),
        (
            "private typealias A = Box<Mod>\ninternal fun f(x: A) {}",
            &[],
        ),
    ]);
}

/// A function type is made of its parameters, its receiver and its result.
#[test]
fn an_alias_of_a_function_type_exposes_its_parts() {
    for (aliased, class) in [
        ("(Hidden) -> Pub", "Hidden"),
        ("Hidden.() -> Pub", "Hidden"),
        ("(Pub) -> Mod", "Mod"),
        ("context(Hidden) (Pub) -> Pub", "Hidden"),
        ("(Box<Hidden>) -> Pub", "Hidden"),
    ] {
        exposed(&[(
            &format!("private typealias A = {aliased}\nfun f(x: «A») {{}}"),
            &[("f", "parameter", class)],
        )]);
    }
    exposed(&[("private typealias A = (Pub) -> Face\nfun f(x: A) {}", &[])]);
}

/// Internal is less than public, and private is less than internal.
#[test]
fn the_visibility_of_the_declaration_is_the_measure() {
    exposed(&[
        ("internal fun f(x: Mod) {}", &[]),
        (
            "internal fun f(x: «Hidden») {}",
            &[("f", "parameter", "Hidden")],
        ),
        ("private fun f(x: Hidden, y: Mod) {}", &[]),
        ("public fun f(x: «Mod») {}", &[("f", "parameter", "Mod")]),
        (
            "open class C { protected fun f(x: «Mod») {} }",
            &[("f", "parameter", "Mod")],
        ),
        (
            "open class C { protected fun f(x: «Hidden») {} }",
            &[("f", "parameter", "Hidden")],
        ),
    ]);
}

/// A member is no more visible than the classes around it.
#[test]
fn the_declarations_around_limit_a_member() {
    exposed(&[
        ("private class C { fun f(x: Hidden) {} }", &[]),
        ("internal class C { fun f(x: Mod) {} }", &[]),
        (
            "internal class C { fun f(x: «Hidden») {} }",
            &[("f", "parameter", "Hidden")],
        ),
        ("private class C { class D { val x: Hidden? = null } }", &[]),
        ("private object O { fun f(x: Hidden) {} }", &[]),
        (
            "object O { fun f(x: «Mod») {} }",
            &[("f", "parameter", "Mod")],
        ),
        (
            "class C { private companion object { fun f(x: Hidden) {} } }",
            &[],
        ),
        (
            "interface I { fun f(x: «Mod»)\n private fun g(x: Mod) {} }",
            &[("f", "parameter", "Mod")],
        ),
        (
            "fun interface I { fun f(): «Mod» }",
            &[("f", "return", "Mod")],
        ),
        (
            "enum class E { A; fun f(x: «Hidden») {} }",
            &[("f", "parameter", "Hidden")],
        ),
    ]);
}

/// A class nested in a less visible one is as hidden as that one.
#[test]
fn a_nested_type_is_as_visible_as_the_classes_around_it() {
    exposed(&[
        (
            "class C { private class P\n fun f(x: «P») {} }",
            &[("f", "parameter", "P")],
        ),
        (
            "class C { private class P { class Q }\n fun f(x: P.«Q») {} }",
            &[("f", "parameter", "Q")],
        ),
        (
            "class C { companion object { private class P }\n fun f(x: «P») {} }",
            &[("f", "parameter", "P")],
        ),
        ("class C { private class P { fun f(x: P) {} } }", &[]),
        (
            "private class C { class P }\nfun f(x: C.«P») {}",
            &[("f", "parameter", "P")],
        ),
        ("class C { class P\n fun f(x: P) {} }", &[]),
    ]);
}

/// A protected type is for the subclasses of the class that declares it, so a
/// protected member of that class or of a subclass may name it.
#[test]
fn a_protected_type_is_exposed_outside_the_subclasses() {
    exposed(&[
        (
            "open class C { protected class N\n fun f(x: «N») {} }",
            &[("f", "parameter", "N")],
        ),
        (
            "open class C { protected class N\n internal fun f(x: «N») {} }",
            &[("f", "parameter", "N")],
        ),
        (
            "open class C { protected class N\n protected fun f(x: N) {} }",
            &[],
        ),
        (
            "open class C { protected class N\n private fun f(x: N) {} }",
            &[],
        ),
        (
            "open class C { protected open class N }
             open class D : C() { protected fun f(x: N) {}\n fun g(x: «N») {} }",
            &[("g", "parameter", "N")],
        ),
        (
            "open class C { protected open class N }
             open class D : C() { open class E { protected fun f(x: «N») {} } }",
            &[("f", "parameter", "N")],
        ),
        (
            "open class C { protected class N { protected class M }
               protected fun f(x: N) {} }",
            &[],
        ),
        // Each protected level needs a class of its own.
        (
            "open class C { protected open class N { protected class M
               protected fun f(x: M) {} } }",
            &[],
        ),
    ]);
}

#[test]
fn a_constructor_parameter_takes_the_access_of_the_constructor() {
    const P: &str = "constructor parameter";
    exposed(&[
        ("class C(x: «Hidden»)", &[("C", P, "Hidden")]),
        ("class C(x: Pub)", &[]),
        ("class C internal constructor(x: Mod)", &[]),
        (
            "class C internal constructor(x: «Hidden»)",
            &[("C", P, "Hidden")],
        ),
        ("class C private constructor(x: Hidden)", &[]),
        (
            "open class C protected constructor(x: «Mod»)",
            &[("C", P, "Mod")],
        ),
        ("internal class C(x: Mod)", &[]),
        (
            "class C { constructor(x: «Hidden») }",
            &[("C", P, "Hidden")],
        ),
        ("class C { internal constructor(x: Mod) }", &[]),
        ("class C { private constructor(x: Hidden) }", &[]),
        (
            "class C { protected constructor(x: «Mod») }",
            &[("C", P, "Mod")],
        ),
        // The constructors of a sealed and an enum class are never public.
        ("sealed class C(x: Hidden)", &[]),
        ("sealed class C { constructor(x: Hidden) }", &[]),
        ("enum class C(x: Hidden?) { A(null) }", &[]),
        ("enum class C { A(null); constructor(x: Hidden?) }", &[]),
        ("class C() { constructor(x: Pub) : this() }", &[]),
    ]);
}

/// kotlinc checks a constructor's property where the parameter passes, so one
/// type has one report.
#[test]
fn a_constructor_property_has_an_access_of_its_own() {
    const P: &str = "constructor parameter";
    exposed(&[
        ("class C(val x: «Hidden»)", &[("C", P, "Hidden")]),
        ("class C(private val x: «Hidden»)", &[("C", P, "Hidden")]),
        ("class C(internal val x: «Mod»)", &[("C", P, "Mod")]),
        (
            "class C internal constructor(val x: «Mod»)",
            &[("C", "property", "Mod")],
        ),
        (
            "class C internal constructor(var x: «Mod», y: Mod)",
            &[("C", "property", "Mod")],
        ),
        ("class C internal constructor(private val x: Mod)", &[]),
        ("class C internal constructor(internal val x: Mod)", &[]),
        (
            "class C private constructor(val x: «Hidden»)",
            &[("C", "property", "Hidden")],
        ),
        (
            "enum class C(val x: «Hidden»?) { A(null) }",
            &[("C", "property", "Hidden")],
        ),
        ("sealed class C(val x: «Mod»)", &[("C", "property", "Mod")]),
        ("private class C(val x: Hidden)", &[]),
    ]);
}

/// An override that writes no visibility has its overridden member's.
#[test]
fn an_override_has_the_visibility_of_what_it_overrides() {
    exposed(&[
        (
            "abstract class C { internal abstract fun f(x: Mod) }
             class D : C() { override fun f(x: Mod) {} }",
            &[],
        ),
        (
            "internal interface C { fun f(x: Mod) }
             class D : C { override fun f(x: «Mod») {} }",
            &[("f", "parameter", "Mod")],
        ),
        (
            "abstract class C { internal abstract val x: Mod }
             class D : C() { override val x: Mod get() = Mod() }",
            &[],
        ),
        (
            "abstract class C { internal abstract val x: Mod }
             class D(override val x: «Mod») : C()",
            &[("D", "constructor parameter", "Mod")],
        ),
        (
            "abstract class C { internal abstract val x: Mod }
             class D internal constructor(override val x: Mod) : C()",
            &[],
        ),
        // A written visibility is the one that counts.
        (
            "abstract class C { internal abstract fun f(x: Mod) }
             class D : C() { public override fun f(x: «Mod») {} }",
            &[("f", "parameter", "Mod")],
        ),
        (
            "class D { override fun f(x: «Mod») {} }",
            &[("f", "parameter", "Mod")],
        ),
    ]);
}

#[test]
fn what_a_body_declares_is_exposed_to_nobody() {
    exposed(&[
        ("fun f() { fun g(x: Hidden) {} }", &[]),
        ("fun f() { class C(val x: Hidden) : HI }", &[]),
        ("fun f() = object { fun g(x: Hidden) {} }", &[]),
        ("class C { init { fun g(x: Hidden) {} } }", &[]),
        (
            "val x: Pub get() { class C(x: Hidden)\n return Pub() }",
            &[],
        ),
        ("val x = { fun g(x: Hidden) {} }", &[]),
    ]);
}

#[test]
fn an_unfinished_header_exposes_nothing() {
    let fixture = Fixture::new(|| Box::new(KotlinExposedVisibilityCheck)).malformed();
    for source in [
        "fun f(x: ) {}",
        "val x:",
        "class C(val x: )",
        "typealias A =",
        "class C : ",
        "context() fun f() {}",
    ] {
        fixture.silent(&format!("{TYPES}{source}"));
    }
}

/// The report follows an edit of the file that declares the type.
#[test]
fn a_report_follows_the_visibility_edited_into_another_file() {
    let mut db = TestDb::new();
    let (types, _) = db.add_file_at("Types.kt", "internal class Own", Language::Kotlin);
    let source = "fun f(x: Own) {}";
    let (file, _) = db.add_file_at("Main.kt", source, Language::Kotlin);
    db.seal_workspace();
    let found = |db: &TestDb| reports_of(db, file, Box::new(KotlinExposedVisibilityCheck));
    let args = ["f", "parameter", "Own"].map(str::to_string).to_vec();
    assert_eq!(
        found(&db),
        [(9, 12, DiagnosticKind::KExposedVisibility, args)],
        "the type is internal"
    );
    db.set_file_text(types, "class Own");
    assert_eq!(found(&db), [], "the type is public");
}

/// A private class shows its members to its file, which is more than the class
/// that a private member is for. kotlinc reports each of these.
#[test]
fn a_private_class_exposes_its_private_nested_class_to_the_file() {
    const H: &str = "private class H";
    for (body, name, position) in [
        ("fun f(x: «H») {}", "f", "parameter"),
        ("internal fun f(x: «H») {}", "f", "parameter"),
        ("protected fun f(x: «H») {}", "f", "parameter"),
        ("fun f(): «H»? = null", "f", "return"),
        ("fun f(x: List<«H»>) {}", "f", "parameter"),
        ("val x: «H»? = null", "x", "property"),
        ("class D { fun f(x: «H») {} }", "f", "parameter"),
        ("companion object { fun f(x: «H») {} }", "f", "parameter"),
        ("class D(x: «H»)", "D", "constructor parameter"),
        ("class D<T : «H»>", "D", "type-parameter bound"),
    ] {
        exposed(&[(
            &format!("private open class C {{ {H}\n {body} }}"),
            &[(name, position, "H")],
        )]);
    }
    exposed(&[
        (
            "private class C(x: «H») { private class H }",
            &[("C", "constructor parameter", "H")],
        ),
        (
            "private object O { private class H\n fun f(x: «H») {} }",
            &[("f", "parameter", "H")],
        ),
        // A private member, or one of a private member, is for the class.
        (
            "private class C { private class H\n private fun f(x: H) {} }",
            &[],
        ),
        (
            "private class C { private class H\n private class D { fun f(x: H) {} } }",
            &[],
        ),
        (
            "private class C private constructor(x: H) { private class H }",
            &[],
        ),
        ("private sealed class C(x: H) { private class H }", &[]),
        (
            "private enum class C(x: H?) { A(null); private class H }",
            &[],
        ),
        (
            "class C { private class H\n private class D { fun f(x: H) {} } }",
            &[],
        ),
        // What the file can use is no less visible than a private class.
        ("private class D\nprivate class C { fun f(x: D) {} }", &[]),
        ("private class C { class D\n fun f(x: D) {} }", &[]),
        // A private top-level function or property isn't compared.
        ("class C { private class H }\nprivate fun f(x: C.H) {}", &[]),
        (
            "class C { private class H }\nprivate val x: C.H? = null",
            &[],
        ),
        (
            "class C { private class H }\nprivate class D(x: C.«H»)",
            &[("D", "constructor parameter", "H")],
        ),
    ]);
}

/// Who can use a name, as a set of places: the class around it, the rest of its
/// file, of its module, and other modules, each with the subclasses of the class
/// told apart.
type Users = u8;

const CLASS: Users = 1;
const FILE: Users = 2;
const FILE_SUBCLASS: Users = 4;
const MODULE: Users = 8;
const MODULE_SUBCLASS: Users = 16;
const OTHER: Users = 32;
const OTHER_SUBCLASS: Users = 64;

/// The users of a member of a class of the visibility `outer`. kotlinc takes every
/// member that a private class shows as private in the file.
fn member_users(outer: &str, visibility: &str) -> Users {
    match (outer, visibility) {
        ("private", "protected" | "internal") => users("private", false),
        _ => users(outer, false) & users(visibility, true),
    }
}

/// The users of a class member and of a top-level declaration by the modifier.
fn users(visibility: &str, member: bool) -> Users {
    match (visibility, member) {
        ("private", true) => CLASS,
        ("private", false) => CLASS | FILE | FILE_SUBCLASS,
        ("internal", _) => CLASS | FILE | FILE_SUBCLASS | MODULE | MODULE_SUBCLASS,
        ("protected", _) => CLASS | FILE_SUBCLASS | MODULE_SUBCLASS | OTHER_SUBCLASS,
        _ => users("internal", member) | OTHER | OTHER_SUBCLASS,
    }
}

/// Every pair of visibilities, in a class of every visibility: a function
/// exposes a type exactly when one of its users is none of the type's. kotlinc
/// gives the same answer for each of these sources.
#[test]
fn a_type_is_exposed_to_the_users_that_it_does_not_have() {
    const MEMBER: [&str; 4] = ["private", "protected", "internal", "public"];
    const TOP: [&str; 3] = ["private", "internal", "public"];
    let fixture = Fixture::new(|| Box::new(KotlinExposedVisibilityCheck));
    for outer in TOP {
        for function in MEMBER {
            let allowed = member_users(outer, function);
            let nested = MEMBER.map(|visibility| {
                let source = format!(
                    "{outer} open class C {{ {visibility} class T\n {function} fun f(x: T) {{}} }}"
                );
                (source, member_users(outer, visibility))
            });
            let beside = TOP.map(|visibility| {
                let source = format!(
                    "{outer} open class C {{ {function} fun f(x: T) {{}} }}\n{visibility} class T"
                );
                (source, users(visibility, false))
            });
            for (source, of_type) in nested.into_iter().chain(beside) {
                if allowed & !of_type == 0 {
                    fixture.silent(&source);
                } else {
                    fixture.reports(
                        &source.replace("x: T", "x: «T»"),
                        &[(DiagnosticKind::KExposedVisibility, &["f", "parameter", "T"])],
                    );
                }
            }
        }
    }
}
