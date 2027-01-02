// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The bare type names of `is` tests that neither ordinary nor
//! context-sensitive resolution finds.

use vlie_diagnostics::DiagnosticKind::KUnresolvedTypeRef;

use crate::support::{Project, SCOPE_FUNCTIONS};

/// The option that lets a tested value's type resolve a bare name.
const CONTEXT_SENSITIVE: &[&str] = &["-Xcontext-sensitive-resolution"];

/// A sealed class whose nested subclasses a test may name alone.
const RESULT: &str = "\
package app
sealed class Result {
    class Done : Result()
    object Waiting : Result()
    class Listed<T> : Result()
}
class Ordinary
typealias Renamed = Ordinary
";

#[track_caller]
fn assert_tests(source: &str) -> Vec<Vec<String>> {
    let source = format!("package app\n{source}");
    Project::new(&[SCOPE_FUNCTIONS, RESULT], &source)
        .options(CONTEXT_SENSITIVE)
        .expect(KUnresolvedTypeRef)
}

#[test]
fn a_name_nested_in_the_tested_type_resolves() {
    let found = assert_tests(
        "\
fun expression(r: Result) = r is Done || r !is Waiting || r is «Absent»
fun condition(r: Result) = when (r) {
    is Done -> 1
    !is Waiting -> 2
    is «Absent» -> 3
    else -> 4
}
",
    );
    assert_eq!(found[0][0], "Absent");
    assert_eq!(found.len(), 2);
}

/// The class of the value decides, so a name nested in another class is no
/// more found than one nothing declares.
#[test]
fn a_name_nested_in_another_class_does_not_resolve() {
    assert_tests(
        "class Other { class Inside }\n\
         fun f(r: Result, o: Other, n: Int) = \
         r is «Inside» || o is Inside || o is «Done» || n is «Done»",
    );
}

/// The type of the value gives the names it declares itself, however it is
/// stated, and not those of its companion object, its subclasses or its
/// enum entries.
#[test]
fn only_a_name_the_tested_type_itself_declares_resolves() {
    assert_tests(
        "\
sealed class Sealed {
    class Sub : Sealed()
    companion object { class Deep : Sealed() }
}
sealed interface Shape {
    class Round : Shape
    sealed interface Lower : Shape { class Leaf : Lower }
}
enum class Mode { FAST }
typealias Aliased = Result
fun unrelated(s: Sealed) = s is Sub || s is «Deep»
fun shape(s: Shape) = s is Round || s is Lower || s is «Leaf»
fun lower(s: Shape.Lower) = s is Leaf
fun entry(m: Mode) = m is «FAST»
fun alias(r: Aliased) = r is Done
fun nullable(r: Result?) = r is Done
fun <T : Result> bounded(r: T) = r is Done || r is «Absent»
fun subject(r: Any) = when (val x = r as Result) { is Done -> 1; is «Absent» -> 2; else -> 3 }
fun narrowed(r: Any) = r is Result && r is Done
fun unnarrowed(r: Any) = r is «Done»
",
    );
}

#[test]
fn a_name_ordinary_resolution_finds_is_not_reported() {
    assert_tests(
        "\
fun <T> generic(r: Any) = r is T
class Holder<T> { fun f(r: Any) = r is T }
fun f(r: Any): Boolean {
    class Local
    return r is Ordinary || r is Renamed || r is Local || r is Result || r is Result.Done
}
",
    );
}

/// The semantic check reports a name in every other position, so this one
/// does not.
#[test]
fn a_name_in_another_position_is_left_to_the_semantic_check() {
    assert_tests(
        "\
val declared: Absent? = null
fun parameter(a: Absent): Absent = a
fun cast(a: Any) = a as Absent
fun argument(a: Any) = a is List<Absent>
fun generic(a: Any) = a is Absent<Int>
fun qualified(a: Any) = a is Absent.Inside || a is Result.Absent
fun function(a: Any) = a is (Absent) -> Unit
",
    );
}

#[test]
fn a_nullable_or_parenthesized_name_is_still_a_bare_name() {
    assert_tests(
        "fun f(r: Result?) = r is Done? || r is (Done) || r is «Absent»? || r is («Absent»)",
    );
}

/// Every body of the file is read, the ones in its classes, properties and
/// literals included.
#[test]
fn a_test_resolves_in_every_kind_of_body() {
    assert_tests(
        "\
class C(val r: Result, val first: Boolean = r is Done || r is «Absent») {
    val member = r is Done || r is «Absent»
    val read: Boolean get() = r is Done || r is «Absent»
    init { r is Done || r is «Absent» }
    fun literal() = run { r is Done || r is «Absent» }
    fun local() = object { fun f() = r is Done || r is «Absent» }
}
val top = Result.Done() is Done
",
    );
}

/// A script's own statements are a body too.
#[test]
fn a_test_resolves_in_the_statements_of_a_script() {
    Project::script(
        &[RESULT],
        "\
import app.Result
val r: Result = Result.Done()
val done = r is Done
if (r is Waiting) { }
when (r) { is Done -> 1; is «Absent» -> 2; else -> 3 }
fun inside(r: Result) = r is Done || r is «Absent»
",
    )
    .options(CONTEXT_SENSITIVE)
    .expect(KUnresolvedTypeRef);
}

/// Without the feature the semantic check reports every unresolved name,
/// and this check none.
#[test]
fn the_check_runs_only_with_context_sensitive_resolution() {
    let source = "package app\nfun f(r: Result) = r is «Absent»";
    let plain = source.replace(['«', '»'], "");
    let mut project = Project::new(&[RESULT], source).options(CONTEXT_SENSITIVE);
    project.expect(KUnresolvedTypeRef);
    for options in [&[][..], &["-Xcontext-parameters"]] {
        project.set_options(options);
        project.edit(&plain);
        project.expect(KUnresolvedTypeRef);
    }
    project.set_options(CONTEXT_SENSITIVE);
    project.edit(source);
    project.expect(KUnresolvedTypeRef);
}

/// The report follows an edit of the class the value is of.
#[test]
fn declaring_the_nested_class_resolves_the_name() {
    let source = "package app\nfun f(r: Result) = r is «Later»";
    let mut project = Project::new(&[RESULT], source).options(CONTEXT_SENSITIVE);
    project.expect(KUnresolvedTypeRef);
    project.edit_library(0, &RESULT.replace("class Done", "class Later"));
    assert!(project.findings(KUnresolvedTypeRef).is_empty());
    project.edit_library(0, RESULT);
    project.expect(KUnresolvedTypeRef);
}
