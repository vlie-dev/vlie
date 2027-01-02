// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The written types kotlinc calls redundant under `-Wextra`: a `Unit` return
//! type, and the type of a setter's parameter.

use vlie_analysis_declarations_kotlin::semantic::redundant::{
    KotlinRedundantReturnUnitTypeCheck, KotlinRedundantSetterParameterTypeCheck,
};
use vlie_diagnostics::DiagnosticKind;

use crate::marked::Fixture;

/// Typealiases of `Unit` and of a type that isn't it.
const ALIASES: &str = "package lib
class Other
typealias U = Unit
typealias UU = U
typealias Nullable = Unit?
typealias Action = () -> Unit
typealias Else = Other
typealias Gen<T> = Unit\n";

fn unit_return() -> Fixture {
    Fixture::new(|| Box::new(KotlinRedundantReturnUnitTypeCheck)).with("Aliases.kt", ALIASES)
}

/// Assert that each source reports each marked return type.
#[track_caller]
fn redundant_returns(sources: &[&str]) {
    let fixture = unit_return().flag("-Wextra");
    for source in sources {
        let count = source.matches('«').count();
        let expected = vec![(DiagnosticKind::KRedundantReturnUnitType, &[][..]); count];
        fixture.reports(source, &expected);
    }
}

#[test]
fn a_written_unit_return_is_redundant_on_every_named_function() {
    redundant_returns(&[
        "fun f(): «Unit» {}",
        "fun f(): «kotlin.Unit» {}",
        "fun f() {}",
        "fun Int.f(): «Unit» {}",
        "fun <T> f(x: T): «Unit» {}",
        "fun f() { fun g(): «Unit» {} }",
        "class C { fun f(): «Unit» {} }",
        "class C { companion object { fun f(): «Unit» {} } }",
        "interface I { fun f(): «Unit»\n suspend fun g(): «Unit» }",
        "abstract class C { abstract fun f(): «Unit» }",
        "fun f(x: Unit, y: () -> Unit): «Unit» {}",
        "fun Unit.f(): «Unit» {}",
    ]);
}

/// An expression body states the type of the expression.
#[test]
fn a_unit_return_of_an_expression_or_an_anonymous_function_is_kept() {
    redundant_returns(&[
        "fun f(): Unit = Unit",
        "fun f(): Unit =\n  g()\nfun g() {}",
        "val f = fun(): Unit {}",
        "fun f(x: Int = 1): «Unit» {}",
        "val p: Unit get() = Unit",
        "val p: Unit get() { return Unit }",
    ]);
}

#[test]
fn an_alias_of_unit_is_unit_and_any_other_type_is_not() {
    redundant_returns(&[
        "import lib.*\nfun f(): «U» {}",
        "import lib.*\nfun f(): «UU» {}",
        "fun f(): «lib.UU» {}",
        "import lib.U as Nothing1\nfun f(): «Nothing1» {}",
        "import lib.*\nfun f(): «Gen<Int>» {}",
        "import lib.*\nfun f(): Nullable { return null }",
        "import lib.*\nfun f(): Action { return {} }",
        "import lib.*\nfun f(): Else { return Other() }",
        "fun f(): Unit? { return null }",
        "fun f(): () -> Unit { return {} }",
        "fun f(): Gone {}",
        "fun f(): gone.Unit {}",
    ]);
}

/// Parentheses leave the type what it is, and the whole written type is
/// redundant.
#[test]
fn a_parenthesized_unit_is_reported_with_its_parentheses() {
    redundant_returns(&["fun f(): «(Unit)» {}", "fun f(): «((Unit))» {}"]);
}

/// What the name `Unit` means is decided where it is written.
#[test]
fn a_nearer_declaration_named_unit_is_another_type() {
    redundant_returns(&[
        "class C { class Unit\n fun f(): Unit { return Unit() } }",
        "class C { class Unit\n fun f(): «kotlin.Unit» {} }",
        "class C { class Unit }\nfun f(): «Unit» {}",
        "fun <Unit> f(): Unit { throw Gone() }",
        "class C<Unit> { fun f(): Unit { throw Gone() } }",
        "fun <T : Unit> f(): T { throw Gone() }",
        "class Unit\nfun f(): Unit { return Unit() }",
        "class C { typealias U = Unit\n fun f(): «U» {} }",
    ]);
}

/// An annotation makes the written type more than `Unit`.
#[test]
fn an_annotated_unit_is_kept() {
    redundant_returns(&[
        "fun f(): @Tag Unit {}",
        "fun f(): (@Tag Unit) {}",
        "@Tag fun f(): «Unit» {}",
        "fun f(@Tag x: Int): «Unit» {}",
    ]);
}

#[test]
fn an_unfinished_return_type_is_not_redundant() {
    let fixture = unit_return().flag("-Wextra").malformed();
    for source in ["fun f(): {}", "fun f: Unit {}", "fun (): Unit {}"] {
        fixture.silent(source);
    }
}

fn setter() -> Fixture {
    Fixture::new(|| Box::new(KotlinRedundantSetterParameterTypeCheck))
}

/// Assert that each source reports the marked type of each named parameter.
#[track_caller]
fn redundant_setters(cases: &[(&str, &[&str])]) {
    let fixture = setter().flag("-Wextra");
    for (source, names) in cases {
        let args: Vec<[&str; 1]> = names.iter().map(|name| [*name]).collect();
        let expected: Vec<_> = args
            .iter()
            .map(|args| (DiagnosticKind::KRedundantSetterParameterType, &args[..]))
            .collect();
        fixture.reports(source, &expected);
    }
}

#[test]
fn a_setter_parameter_restates_the_type_of_the_property() {
    redundant_setters(&[
        ("var x: Int = 1\n  set(value: «Int») {}", &["value"]),
        ("var x: Int = 1\n  set(value) {}", &[]),
        ("var x: Int = 1\n  private set", &[]),
        ("var x: Int = 1\n  get() = 1", &[]),
        ("var x = 1\n  set(v: «Int») {}", &["v"]),
        ("var x: Int = 1\n  private set(v: «Int») {}", &["v"]),
        ("var x: Any = 1\n  set(v: «kotlin.Any») {}", &["v"]),
        (
            "var x: (Int) -> Int = { 1 }\n  set(v: «(Int) -> Int») {}",
            &["v"],
        ),
        ("var x: Int? = 1\n  set(v: «Int?») {}", &["v"]),
        ("class C { var x = 1\n  set(v: «Int») {} }", &["v"]),
        ("var Int.x: Int\n  get() = 1\n  set(v: «Int») {}", &["v"]),
        // A function named `set` is no setter.
        ("fun set(v: Int) {}", &[]),
        // A type that isn't the property's is the same report.
        ("var x: Int = 1\n  set(v: «Gone») {}", &["v"]),
    ]);
}

/// The message names the parameter as the code reads it.
#[test]
fn a_setter_report_names_the_parameter_without_its_trivia() {
    redundant_setters(&[
        ("var x = 1\n  set(`a b`: «Int») {}", &["a b"]),
        ("var x = 1\n  set(/* new */ v: «Int») {}", &["v"]),
        (
            "var x = 1\n  set(\n    // new\n    v: «Int»,\n  ) {}",
            &["v"],
        ),
        ("var x = 1\n  set(@Tag v: «Int») {}", &["v"]),
    ]);
}

#[test]
fn an_unfinished_setter_has_no_type_to_report() {
    let fixture = setter().flag("-Wextra").malformed();
    for source in [
        "var x = 1\n  set() {}",
        "var x = 1\n  set(v: ) {}",
        "var x = 1\n  set(",
    ] {
        fixture.silent(source);
    }
}

/// Both are extra warnings of kotlinc, off without the option.
#[test]
fn the_redundant_types_are_reported_under_wextra_alone() {
    const RETURN: &str = "fun f(): Unit {}";
    const SETTER: &str = "var x = 1\n  set(v: Int) {}";
    unit_return().silent(RETURN);
    setter().silent(SETTER);
    unit_return().flag("-Wextra").flag("-nowarn").silent(RETURN);
}
