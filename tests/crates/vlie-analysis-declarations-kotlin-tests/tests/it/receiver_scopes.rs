// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Where `this` and `super` have a receiver: the verdicts of kotlinc's
//! `NO_THIS`, `SUPER_NOT_AVAILABLE` and `AMBIGUOUS_SUPER`.

use vlie_analysis_declarations_kotlin::semantic::receivers::{
    KotlinAmbiguousSuperCheck, KotlinNoThisCheck, KotlinSuperNotAvailableCheck,
};
use vlie_diagnostics::DiagnosticKind;

use crate::marked::Fixture;

/// Assert that each source reports every marked `this`, and no other.
#[track_caller]
fn no_this(sources: &[&str]) {
    let fixture = Fixture::new(|| Box::new(KotlinNoThisCheck));
    for source in sources {
        let count = source.matches('«').count();
        fixture.reports(source, &vec![(DiagnosticKind::KNoThis, &[][..]); count]);
    }
}

#[test]
fn a_class_body_gives_this() {
    no_this(&[
        "fun f() { «this» }",
        "class C { fun f() { this } }",
        "class C { val x = this }",
        "class C { init { this } }",
        "class C { constructor() { this } }",
        "class C { val x: Any get() = this }",
        "interface I { fun f(x: Any = this) }",
        "object O { fun f() = this }",
        "class C { companion object { fun f() = this } }",
        "enum class E { A { fun f() = this }; }",
        "fun f() = object { fun g() = this }",
        "val a = object { val b = this }",
        // A class header is before the instance, which is another report.
        "open class B(x: Any)\nclass C : B(this)",
        "class C(x: Any = this)",
    ]);
}

#[test]
fn an_extension_function_gives_this_to_its_body_and_defaults() {
    no_this(&[
        "fun Int.f() { this }",
        "fun Int.f() = this",
        "fun Int.f(x: Any = this) {}",
        "fun f(x: Any = «this») {}",
        "fun f() = «this»",
        "val a = fun Int.() { this }",
        "val a = fun() { «this» }",
        "fun <T> T.f() = this",
        "fun Int?.f() = this",
    ]);
}

/// kotlinc gives the initializer and the delegate of an extension property no
/// receiver, since no instance is extended there.
#[test]
fn an_extension_property_gives_this_to_its_accessors_alone() {
    no_this(&[
        "val Int.p: Any get() = this",
        "val Int.p: Any get() { return this }",
        "var Int.p: Any\n  get() = 1\n  set(v) { this }",
        "val p: Any get() = «this»",
        "var p: Any\n  get() = 1\n  set(v) { «this» }",
        "val Int.p: Any = «this»",
        "val Int.p: Any by «this»",
        "class C { val Int.p: Any by this }",
    ]);
}

/// The annotations of a declaration are written outside it, those of a
/// parameter outside the function.
#[test]
fn the_annotations_of_a_declaration_see_the_receiver_around_it() {
    no_this(&[
        "@Tag(«this») class C",
        "@Tag(«this») object O",
        "@Tag(«this») interface I",
        "@Tag(«this») fun Int.f() {}",
        "@Tag(«this») val Int.p: Int get() = 1",
        "val Int.p: Int @Tag(«this») get() = this",
        "var Int.p: Int\n  get() = 1\n  @Tag(«this») set(v) { this }",
        "var Int.p: Int\n  get() = 1\n  set(@Tag(«this») v) { this }",
        "fun Int.f(@Tag(«this») x: Int) { this }",
        "val a = fun Int.(@Tag(«this») x: Int) { this }",
        // What is around the declaration can still give one.
        "class C { @Tag(this) fun f() {} }",
        "class C { @Tag(this) class D }",
        "fun Int.f() { @Tag(this) val x = 1 }",
        "fun Int.f() { fun Int.g(@Tag(this) x: Int) {} }",
        "fun f() { @Tag(«this») val x = 1 }",
    ]);
}

/// A nested declaration without a receiver of its own keeps the outer one, and
/// its own receiver ends with it.
#[test]
fn a_receiver_reaches_into_nested_functions_and_ends_with_its_own() {
    no_this(&[
        "fun Int.f() { fun g() { this } }",
        "fun Int.f() { val g = fun() { this } }",
        "fun f() { fun Int.g() { this }\n «this» }",
        "fun f() { fun Int.g() { fun h() { this } }\n fun i() { «this» } }",
        "fun f() { class C { fun g() = this }\n «this» }",
        "fun f() { val o = object { fun g() = this }\n «this» }",
        "class C { fun f() { fun g() { this } } }",
        "class C\nfun f() { «this» }",
    ]);
}

/// A lambda's receiver depends on the call it is passed to, so a `this` in one
/// is never reported, and the lambda's end takes that doubt away.
#[test]
fn a_lambda_leaves_this_undecided_until_it_ends() {
    no_this(&[
        "fun f() { with(1) { this } }",
        "fun f() { with(1) { this }\n «this» }",
        "fun f() { «this»\n with(1) { this } }",
        "fun f() { with(1) { with(2) { this }\n this }\n «this» }",
        "fun f() { with(«this») { this } }",
        "val a = { this }",
        "val a by lazy { this }",
        "fun f() { with(1) { fun g() { this } } }",
    ]);
}

/// A local named `this` in backticks is a variable and no receiver.
#[test]
fn a_local_named_like_the_keyword_gives_no_receiver() {
    no_this(&[
        "fun f() { val `this` = 1\n `this`\n «this» }",
        "fun f(`this`: Int) = «this»",
        "fun Int.f(`this`: Int) = this",
        "class C(val x: Int) { fun f(x: Int) = this.x }",
    ]);
}

/// A label is resolved on its own, so its `this` isn't reported here.
#[test]
fn a_labeled_this_is_left_to_label_resolution() {
    no_this(&[
        "fun f() { this@f }",
        "fun f() { this@Gone }",
        "fun f() { «this».toString() }",
        "fun f() { /* who */ «this» }",
    ]);
}

/// Assert that each source reports every marked `super`, and no other.
#[track_caller]
fn no_super(fixture: &Fixture, sources: &[&str]) {
    for source in sources {
        let count = source.matches('«').count();
        let expected = vec![(DiagnosticKind::KSuperNotAvailable, &[][..]); count];
        fixture.reports(source, &expected);
    }
}

#[test]
fn super_needs_a_class_body_around_it() {
    let fixture = Fixture::new(|| Box::new(KotlinSuperNotAvailableCheck));
    no_super(
        &fixture,
        &[
            "fun f() { «super».toString() }",
            "fun Int.f() { «super».toString() }",
            "fun f() { «super»<Any>.toString() }",
            "val a = «super».toString()",
            "val a = { «super».toString() }",
            "class C { fun f() { super.toString() } }",
            "class C { val a = { super.toString() } }",
            "object O { val a = super.toString() }",
            "interface I { fun f() { super.toString() } }",
            "val a = object { val b = super.toString() }",
            "fun f() { class C { fun g() { super.toString() } }\n «super».toString() }",
            "@Tag(«super».hashCode()) class C",
        ],
    );
}

/// A classifier's supertype list is evaluated in the scope around it, so
/// neither a class nor an anonymous object gives its own list a `super`.
#[test]
fn a_supertype_list_sees_the_super_of_the_scope_around() {
    let fixture = Fixture::new(|| Box::new(KotlinSuperNotAvailableCheck));
    no_super(
        &fixture,
        &[
            "open class B(x: Int)\nval a = object : B(«super».hashCode()) {}",
            "open class B(x: Int)\nclass C { val a = object : B(super.hashCode()) {} }",
        ],
    );
}

/// `super` by itself is no expression, which another check reports, and a
/// `super.` with no name is a syntax error.
#[test]
fn a_super_without_a_member_is_not_reported_again() {
    let fixture = Fixture::new(|| Box::new(KotlinSuperNotAvailableCheck)).malformed();
    no_super(
        &fixture,
        &[
            "fun f() { super }",
            "fun f() { super. }",
            "fun f(x: Int) { x.super }",
            "fun f() { «super».toString }",
        ],
    );
}

/// Two interfaces that share members, and one that has a member alone.
const FACES: &str = "interface A { fun f() {}\n fun g(x: Int) {}\n val p: Int get() = 1
  fun d(x: Int, b: () -> Unit) {} }
interface B { fun f() {}\n fun g() {}\n val p: Int get() = 1
  fun d(x: Int, b: () -> Unit) {}\n fun only() {} }
open class Root\n";

/// Assert that `source` reports the marked members, with their names.
#[track_caller]
fn ambiguous(source: &str, names: &[&str]) {
    let args: Vec<[&str; 1]> = names.iter().map(|name| [*name]).collect();
    let expected: Vec<_> = args
        .iter()
        .map(|args| (DiagnosticKind::KAmbiguousSuper, &args[..]))
        .collect();
    Fixture::new(|| Box::new(KotlinAmbiguousSuperCheck))
        .with("Faces.kt", FACES)
        .reports(source, &expected);
}

#[test]
fn a_member_of_two_supertypes_makes_super_ambiguous() {
    for (body, names) in [
        ("super.«f»()", &["f"][..]),
        ("super<A>.f()", &[]),
        ("super.only()", &[]),
        ("super.gone()", &[]),
        ("super.«p»", &["p"]),
        ("super@C.«f»()", &["f"]),
        ("super@Gone.f()", &[]),
        ("(super.«f»())", &["f"]),
        ("val g = { super.«f»() }", &["f"]),
        ("super.«`f`»()", &["f"]),
        // The number of arguments picks no supertype.
        ("super.«g»(1)", &["g"]),
        ("super.«g»()", &["g"]),
        ("super.«d»(1) {}", &["d"]),
        ("super.«d»(1, { })", &["d"]),
    ] {
        ambiguous(
            &format!("class C : A, B {{ fun own() {{ {body} }} }}"),
            names,
        );
    }
}

#[test]
fn the_supertypes_of_the_class_around_decide() {
    for (source, names) in [
        ("class C : A { fun own() { super.f() } }", &[][..]),
        ("class C : B { fun own() { super.f() } }", &[]),
        ("class C : Root(), A { fun own() { super.f() } }", &[]),
        (
            "class C : Root(), A, B { fun own() { super.«f»() } }",
            &["f"],
        ),
        // An unresolved supertype leaves one candidate.
        ("class C : A, Gone { fun own() { super.f() } }", &[]),
        ("class C : Gone, A, B { fun own() { super.«f»() } }", &["f"]),
        ("object O : A, B { fun own() { super.«f»() } }", &["f"]),
        (
            "val o = object : A, B { fun own() { super.«f»() } }",
            &["f"],
        ),
        (
            "class C : A, B by object : B {} { fun own() { super.«f»() } }",
            &["f"],
        ),
        (
            "class N { companion object : A, B { fun own() { super@Companion.f() } } }",
            &[],
        ),
        ("fun own() { super.f() }", &[]),
        ("class C { fun own() { super.f() } }", &[]),
    ] {
        ambiguous(source, names);
    }
}

/// The nearest class decides, unless a label names one further out.
#[test]
fn a_label_selects_the_class_whose_supertypes_decide() {
    for (source, names) in [
        (
            "class C : A, B { inner class D : A { fun own() { super.f() } } }",
            &[][..],
        ),
        (
            "class C : A, B { inner class D : A { fun own() { super@C.«f»() } } }",
            &["f"],
        ),
        (
            "class C : A { inner class D : A, B { fun own() { super@C.f() } } }",
            &[],
        ),
        (
            "class C : A, B { val o = object : A { fun own() { super.f() } } }",
            &[],
        ),
        (
            "class C : A, B { val o = object : A { fun own() { super@C.«f»() } } }",
            &["f"],
        ),
        (
            "class `C D` : A, B { fun own() { super@`C D`.«f»() } }",
            &["f"],
        ),
    ] {
        ambiguous(source, names);
    }
}

#[test]
fn an_unfinished_super_access_names_no_member() {
    Fixture::new(|| Box::new(KotlinAmbiguousSuperCheck))
        .with("Faces.kt", FACES)
        .malformed()
        .silent("class C : A, B { fun own() { super.\n super\n 1.super } }");
}
