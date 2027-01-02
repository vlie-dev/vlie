// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The imports of operator, delegate, destructuring and iteration
//! functions, which a construct calls without writing their names.

use vlie_diagnostics::DiagnosticKind::KUnusedImport;

use crate::support::{Project, SCOPE_FUNCTIONS};

/// A class per construct, with every convention as an extension.
const OPS: &str = "\
package lib
class V
class Pair2
class Bag
class Cursor
class State
class Provider
operator fun V.plus(o: V): V = o
operator fun V.minus(o: V): V = o
operator fun V.times(o: V): V = o
operator fun V.div(o: V): V = o
operator fun V.rem(o: V): V = o
operator fun V.unaryPlus(): V = this
operator fun V.unaryMinus(): V = this
operator fun V.not(): V = this
operator fun V.inc(): V = this
operator fun V.dec(): V = this
operator fun V.rangeTo(o: V): V = o
operator fun V.rangeUntil(o: V): V = o
operator fun V.contains(n: V): Boolean = true
operator fun V.compareTo(o: V): Int = 0
operator fun V.get(n: V): V = this
operator fun V.set(n: V, v: V) {}
operator fun V.invoke(): V = this
operator fun V.plusAssign(o: Int) {}
operator fun V.minusAssign(o: Int) {}
operator fun V.timesAssign(o: Int) {}
operator fun V.divAssign(o: Int) {}
operator fun V.remAssign(o: Int) {}
operator fun Pair2.component1(): V = V()
operator fun Pair2.component2(): V = V()
operator fun Pair2.component3(): V = V()
operator fun Bag.iterator(): Cursor = Cursor()
operator fun Cursor.hasNext(): Boolean = false
operator fun Cursor.next(): V = V()
operator fun State.getValue(a: Any?, p: Any?): V = V()
operator fun State.setValue(a: Any?, p: Any?, v: V) {}
operator fun Provider.provideDelegate(a: Any?, p: Any?): State = State()
operator fun Pair2.component0(): V = V()
";

/// The values the constructs here read, in a file of their own.
const VALUES: &str = "\
package app
import lib.*
fun v() = V()
fun pair() = Pair2()
fun bag() = Bag()
fun state() = State()
fun provider() = Provider()
@Target(AnnotationTarget.TYPE) annotation class OnType(val n: Int)
class Own {
    operator fun plus(o: Own) = o
    operator fun minus(o: Own) = o
    operator fun get(n: Int) = n
    operator fun contains(n: Int) = true
    operator fun iterator() = this
    operator fun hasNext() = false
    operator fun next() = 1
}
fun own() = Own()
";

/// Assert that `uses` uses of the imports of `names` those in `used`.
#[track_caller]
fn assert_used(names: &[&str], uses: &str, used: &[&str]) {
    let imports: Vec<String> = names
        .iter()
        .map(|name| {
            if used.contains(name) {
                format!("import lib.{name}")
            } else {
                format!("«import lib.{name}»")
            }
        })
        .collect();
    let source = format!("package app\n{}\n{uses}", imports.join("\n"));
    Project::new(&[SCOPE_FUNCTIONS, OPS, VALUES], &source).expect(KUnusedImport);
}

/// Each operator of Kotlin calls its own function and no other.
#[test]
fn an_operator_uses_the_function_it_calls() {
    let names = [
        "plus",
        "minus",
        "times",
        "div",
        "rem",
        "unaryPlus",
        "unaryMinus",
        "not",
        "rangeTo",
        "rangeUntil",
        "contains",
        "compareTo",
        "get",
        "invoke",
    ];
    for (expression, name) in [
        ("v() + v()", "plus"),
        ("v() - v()", "minus"),
        ("v() * v()", "times"),
        ("v() / v()", "div"),
        ("v() % v()", "rem"),
        ("+v()", "unaryPlus"),
        ("-v()", "unaryMinus"),
        ("!v()", "not"),
        ("v()..v()", "rangeTo"),
        ("v()..<v()", "rangeUntil"),
        ("v() in v()", "contains"),
        ("v() !in v()", "contains"),
        ("v() < v()", "compareTo"),
        ("v() >= v()", "compareTo"),
        ("v()[v()]", "get"),
        ("v()()", "invoke"),
        ("v().plus(v())", "plus"),
    ] {
        assert_used(&names, &format!("fun use() = {expression}"), &[name]);
    }
}

#[test]
fn an_assignment_uses_the_function_it_calls() {
    let names = [
        "plus",
        "minus",
        "times",
        "div",
        "rem",
        "plusAssign",
        "minusAssign",
        "timesAssign",
        "divAssign",
        "remAssign",
        "inc",
        "dec",
        "get",
        "set",
    ];
    for (statement, used) in [
        ("x += v()", &["plus"][..]),
        ("x -= v()", &["minus"]),
        ("x *= v()", &["times"]),
        ("x /= v()", &["div"]),
        ("x %= v()", &["rem"]),
        ("x += 1", &["plusAssign"]),
        ("x -= 1", &["minusAssign"]),
        ("x *= 1", &["timesAssign"]),
        ("x /= 1", &["divAssign"]),
        ("x %= 1", &["remAssign"]),
        ("x++", &["inc"]),
        ("++x", &["inc"]),
        ("x--", &["dec"]),
        ("x[v()] = v()", &["set"]),
        ("x[v()]", &["get"]),
        ("x = v()", &[]),
    ] {
        assert_used(
            &names,
            &format!("fun use() {{ var x = v(); {statement} }}"),
            used,
        );
    }
}

/// An `in` branch calls `contains` on the value the `when` tests.
#[test]
fn a_when_condition_uses_contains() {
    for (condition, used) in [
        ("when (v()) { in v() -> 1; else -> 2 }", &["contains"][..]),
        ("when (v()) { !in v() -> 1; else -> 2 }", &["contains"]),
        ("when (val x = v()) { in x -> 1; else -> 2 }", &["contains"]),
        ("when (v()) { is Any -> 1; else -> 2 }", &[]),
        ("when (1) { in own() -> 1; else -> 2 }", &[]),
    ] {
        assert_used(&["contains"], &format!("fun use() = {condition}"), used);
    }
}

/// An operator the operands' own class or Kotlin itself provides uses no
/// import.
#[test]
fn an_operator_of_another_class_uses_no_import() {
    assert_used(
        &["plus", "minus", "get", "iterator"],
        "fun use() { own() + own(); own()[1]; own() - own(); for (i in own()) {} }",
        &[],
    );
}

/// A destructured entry calls the component of its position, and an
/// underscore none.
#[test]
fn a_destructured_entry_uses_the_component_of_its_position() {
    let names = ["component1", "component2", "component3"];
    for (statement, used) in [
        ("val (a) = pair()", &["component1"][..]),
        ("val (a, b) = pair()", &["component1", "component2"]),
        ("val (_, b) = pair()", &["component2"]),
        ("val a = pair()", &[]),
        ("pair().let { (a, b) -> a }", &["component1", "component2"]),
    ] {
        assert_used(&names, &format!("fun use() {{ {statement} }}"), used);
    }
    // No position is the zeroth, so this name is no convention.
    assert_used(&["component0"], "fun use() { val (a) = missing() }", &[]);
}

#[test]
fn a_loop_uses_the_three_functions_of_iteration() {
    let names = ["iterator", "hasNext", "next"];
    assert_used(&names, "fun use() { for (i in bag()) {} }", &names);
    assert_used(&names, "fun use() { for (i in own()) {} }", &[]);
    assert_used(&names, "fun use() { bag() }", &[]);
}

/// A delegate is read, written when it is a `var`, and provided when its
/// expression's value provides one.
#[test]
fn a_delegated_property_uses_its_accessors() {
    let names = ["getValue", "setValue", "provideDelegate"];
    for (property, used) in [
        ("val p by state()", &["getValue"][..]),
        ("var p: lib.V by state()", &["getValue", "setValue"]),
        ("val p by provider()", &["getValue", "provideDelegate"]),
        ("val p = state()", &[]),
    ] {
        assert_used(&names, property, used);
        assert_used(&names, &format!("class C {{ {property} }}"), used);
        assert_used(&names, &format!("fun use() {{ {property} }}"), used);
    }
}

/// A construct on a value of unknown type may call the import, and only
/// the functions that construct calls are in doubt.
#[test]
fn an_undecided_construct_keeps_the_imports_it_may_call() {
    let names = ["plus", "component1", "iterator", "getValue", "invoke"];
    for uses in [
        "fun use() = missing() + 1",
        "fun use() { val (a) = missing() }",
        "fun use() { for (i in missing()) {} }",
        "val p by missing()",
    ] {
        // The unresolved name is an error, after which nothing is settled.
        assert_used(&names, uses, &names);
    }
}

/// An alias that is a convention's name is used by what calls it. One that
/// renames an operator to another reports that (K03006), which keeps the
/// import.
#[test]
fn an_alias_to_a_convention_name_is_judged_by_its_calls() {
    let library = "package far\nimport lib.V\nfun V.add(o: V) = o";
    for (import, uses) in [
        ("import far.add as plus", "fun use() = v().plus(v())"),
        ("«import far.add as plus»", "fun use() = own() + own()"),
        ("«import lib.plus as add»", "fun use() = own() + own()"),
        ("import lib.minus as plus", "fun use() = own() + own()"),
    ] {
        Project::new(
            &[SCOPE_FUNCTIONS, OPS, VALUES, library],
            &format!("package app\n{import}\n{uses}"),
        )
        .expect(KUnusedImport);
    }
}

/// A convention imported from an object is a member of that object.
#[test]
fn a_convention_of_an_object_is_used_by_its_construct() {
    let library = "package far\nimport lib.V\n\
                   object Ops { operator fun V.minus(o: V) = o; operator fun V.times(o: V) = o }";
    Project::new(
        &[SCOPE_FUNCTIONS, OPS, VALUES, library],
        "package app\nimport far.Ops.minus\n«import far.Ops.times»\nfun use() = v() - v()",
    )
    .expect(KUnusedImport);
}

/// Every body and initializer of the file is read, wherever it stands.
#[test]
fn a_construct_in_any_body_uses_its_import() {
    for uses in [
        "val top = v() + v()",
        "class C(val p: Any = v() + v())",
        "class C { init { v() + v() } }",
        "class C { val p get() = v() + v() }",
        "class C() { constructor(n: Int) : this() { v() + v() } }",
        "open class B(a: Any)\nclass C : B(v() + v())",
        "fun f(n: Any = v() + v()) = n",
        "val o = object { fun f() = v() + v() }",
        "fun f() { class L { fun g() = v() + v() } }",
        "enum class E(val a: Any) { A(v() + v()) }",
        "interface I\nclass C(i: I) : I by i { val p = v() + v() }",
    ] {
        assert_used(&["plus", "minus"], uses, &["plus"]);
    }
}

/// A place no body is lowered from leaves the constructs in it undecided,
/// and the other imports are still judged.
#[test]
fn a_construct_outside_every_body_keeps_its_import() {
    for uses in [
        "fun use() { val f = { n: @OnType(1 + 1) Int -> n } }",
        "class C { @OnType(1 + 1) init { } }",
    ] {
        assert_used(&["plus", "minus"], uses, &["plus"]);
    }
}

/// The statements of a script are a body too.
#[test]
fn the_constructs_of_a_script_use_their_imports() {
    Project::script(
        &[SCOPE_FUNCTIONS, OPS, VALUES],
        "\
import app.*
import lib.plus
import lib.component1
«import lib.component2»
import lib.iterator
import lib.hasNext
import lib.next
import lib.getValue
«import lib.setValue»
«import lib.minus»
val sum = v() + v()
val (first) = pair()
for (item in bag()) { }
val held by state()
",
    )
    .expect(KUnusedImport);
}

/// The type of an operand decides which function an operator calls, so an
/// edit of its declaration in another file updates the report.
#[test]
fn editing_the_type_of_an_operand_updates_the_report() {
    let values = "package values\nimport lib.V\nfun operand() = V()";
    let source = "package app\nimport lib.plus\nimport values.operand\n\
                  fun use() = operand() + operand()";
    let mut project = Project::new(&[OPS, values], source);
    project.expect(KUnusedImport);
    project.edit_library(1, "package values\nfun operand() = 1");
    let found = project.findings(KUnusedImport);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].args[0], "lib.plus");
    project.edit_library(1, values);
    project.expect(KUnusedImport);
}
