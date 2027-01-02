// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! An `operator` modifier on a function its convention can't call, as
//! kotlinc's `OperatorFunctionChecks` decides it.

use vlie_diagnostics::DiagnosticKind::KInapplicableOperatorModifier;

use crate::support::Project;

/// What `kotlin.reflect` declares of a property.
const REFLECT: &str = "\
package kotlin.reflect
interface KAnnotatedElement
interface KCallable<out R> : KAnnotatedElement
interface KProperty<out V> : KCallable<V>
interface KProperty0<out V> : KProperty<V>
interface KFunction<out R> : KCallable<R>
";

/// Each declaration, with whether its convention can call it, among the
/// imports and classes the declarations name.
#[track_caller]
fn assert_declarations(options: &[&str], cases: &[(&str, bool)]) {
    for &(declaration, applicable) in cases {
        let marked = if applicable {
            declaration.to_owned()
        } else {
            declaration.replacen("operator", "«operator»", 1)
        };
        let source = format!(
            "import kotlin.reflect.*\n\
             open class V\nclass W : V()\nclass Box<T>\n\
             typealias Whole = Int\ntypealias Flag = Boolean\ntypealias Done = Unit\n\
             typealias MaybeInt = Int?\ntypealias Action = () -> Unit\n{marked}\n"
        );
        let project = Project::new(&[REFLECT], &source).options(options);
        project.expect(KInapplicableOperatorModifier);
    }
}

/// As [`assert_declarations`], with each function a member of `V`'s subclass
/// `C`.
#[track_caller]
fn assert_members(cases: &[(&str, bool)]) {
    for &(member, applicable) in cases {
        assert_declarations(
            &[],
            &[(&format!("class C : V() {{ {member} }}"), applicable)],
        );
    }
}

/// kotlinc's `IllegalFunctionName`, and the names that only look like one of
/// a convention.
#[test]
fn a_name_with_no_convention_takes_no_operator() {
    assert_declarations(
        &[],
        &[
            ("operator fun V.foo(o: V) = 1", false),
            ("operator fun V.and(o: V) = 1", false),
            ("operator fun V.mod(o: V) = 1", false),
            ("operator fun V.modAssign(o: V) {}", false),
            ("operator fun V.component() = 1", false),
            ("operator fun V.componentX() = 1", false),
            ("operator fun V.component1a() = 1", false),
            ("operator fun V.Component1() = 1", false),
            ("operator fun V.component1() = 1", true),
            ("operator fun V.component12() = 1", true),
            ("operator fun V.`plus`(o: V) = 1", true),
            ("operator fun V.`no name`(o: V) = 1", false),
            // Collection literals are experimental, and reported as such.
            ("operator fun of(vararg v: V) = 1", true),
        ],
    );
}

/// The report names the function and covers the modifier alone.
#[test]
fn the_report_covers_the_modifier_and_names_the_function() {
    let project = Project::new(
        &[],
        "class V\npublic inline «operator» fun V.`foo`() = 1\nfun V.bar() = 1\n\
         «operator» fun V.plus() = 1\n",
    );
    assert_eq!(
        project.expect(KInapplicableOperatorModifier),
        [["foo"], ["plus"]]
    );
}

#[test]
fn a_function_without_the_modifier_is_not_judged() {
    assert_declarations(
        &[],
        &[
            ("fun V.plus() = 1", true),
            ("fun foo() = 1", true),
            ("infix fun V.foo(o: V) = 1", true),
            (
                "open class B : V() { open operator fun plus(o: V) = 1 }\n\
              class D : B() { override fun plus(o: V) = 1 }",
                true,
            ),
        ],
    );
}

/// Every convention but `of` needs a receiver: a top-level or a local
/// function has none.
#[test]
fn a_convention_needs_a_member_or_an_extension() {
    for signature in [
        "get(i: Int) = 1",
        "set(i: Int, v: Int) {}",
        "getValue(a: Any?, p: KProperty<*>) = 1",
        "setValue(a: Any?, p: KProperty<*>, v: Int) {}",
        "provideDelegate(a: Any?, p: KProperty<*>) = 1",
        "invoke() {}",
        "contains(o: V) = true",
        "iterator() = 1",
        "next() = 1",
        "hasNext() = true",
        "compareTo(o: V) = 1",
        "plus(o: V) = 1",
        "minus(o: V) = 1",
        "times(o: V) = 1",
        "div(o: V) = 1",
        "rem(o: V) = 1",
        "rangeTo(o: V) = 1",
        "rangeUntil(o: V) = 1",
        "unaryPlus() = 1",
        "unaryMinus() = 1",
        "not() = 1",
        "plusAssign(o: V) {}",
        "minusAssign(o: V) {}",
        "timesAssign(o: V) {}",
        "divAssign(o: V) {}",
        "remAssign(o: V) {}",
        "component1() = 1",
    ] {
        assert_declarations(
            &[],
            &[
                (&format!("operator fun {signature}"), false),
                (&format!("fun f() {{ operator fun {signature} }}"), false),
                (&format!("val f = {{ operator fun {signature}; 1 }}"), false),
                (&format!("operator fun V.{signature}"), true),
                (&format!("fun f() {{ operator fun V.{signature} }}"), true),
                (&format!("class C {{ operator fun {signature} }}"), true),
                (&format!("object O {{ operator fun {signature} }}"), true),
                (
                    &format!("fun f() {{ class L {{ operator fun {signature} }} }}"),
                    true,
                ),
                // A function of a member's body is no member.
                (
                    &format!("class C {{ fun f() {{ operator fun {signature} }} }}"),
                    false,
                ),
            ],
        );
    }
}

#[test]
fn inc_and_dec_need_a_receiver_too() {
    assert_declarations(
        &[],
        &[
            ("operator fun inc() = V()", false),
            ("operator fun dec() = V()", false),
            ("fun f() { operator fun inc() = V() }", false),
        ],
    );
}

#[test]
fn a_convention_without_operands_takes_no_parameter() {
    for name in [
        "iterator",
        "next",
        "unaryPlus",
        "unaryMinus",
        "not",
        "component3",
    ] {
        assert_members(&[
            (&format!("operator fun {name}(): V = this"), true),
            (&format!("operator fun {name}(a: Int): V = this"), false),
            (&format!("operator fun {name}(a: Int = 0): V = this"), false),
            (
                &format!("operator fun {name}(vararg a: Int): V = this"),
                false,
            ),
        ]);
    }
}

/// A binary operator gives its one operand, so a default value or a
/// `vararg` has no use.
#[test]
fn a_binary_convention_takes_one_plain_parameter() {
    for name in [
        "plus",
        "minus",
        "times",
        "div",
        "rem",
        "rangeTo",
        "rangeUntil",
    ] {
        assert_members(&[
            (&format!("operator fun {name}(a: Int): V = this"), true),
            (&format!("operator fun {name}(): V = this"), false),
            (
                &format!("operator fun {name}(a: Int, b: Int): V = this"),
                false,
            ),
            (&format!("operator fun {name}(a: Int = 0): V = this"), false),
            (
                &format!("operator fun {name}(vararg a: Int): V = this"),
                false,
            ),
        ]);
    }
    for name in [
        "plusAssign",
        "minusAssign",
        "timesAssign",
        "divAssign",
        "remAssign",
    ] {
        assert_members(&[
            (&format!("operator fun {name}(a: Int) {{}}"), true),
            (&format!("operator fun {name}() {{}}"), false),
            (&format!("operator fun {name}(a: Int, b: Int) {{}}"), false),
            (&format!("operator fun {name}(a: Int = 0) {{}}"), false),
            (&format!("operator fun {name}(vararg a: Int) {{}}"), false),
        ]);
    }
    assert_members(&[
        ("operator fun contains(a: Int) = true", true),
        ("operator fun contains() = true", false),
        ("operator fun contains(a: Int = 0) = true", false),
        ("operator fun contains(vararg a: Int) = true", false),
        ("operator fun compareTo(a: Int) = 0", true),
        ("operator fun compareTo() = 0", false),
        ("operator fun compareTo(a: Int = 0) = 0", false),
    ]);
}

#[test]
fn an_indexed_convention_takes_its_indices_and_a_plain_value() {
    assert_members(&[
        ("operator fun get(i: Int) = 1", true),
        ("operator fun get(i: Int, j: Int) = 1", true),
        ("operator fun get(i: Int = 0) = 1", true),
        ("operator fun get(vararg i: Int) = 1", true),
        ("operator fun get() = 1", false),
        ("operator fun set(i: Int, v: Int) {}", true),
        ("operator fun set(i: Int, j: Int, v: Int) {}", true),
        ("operator fun set(i: Int = 0, v: Int) {}", true),
        ("operator fun set(vararg i: Int, v: Int) {}", true),
        ("operator fun set(v: Int) {}", false),
        ("operator fun set() {}", false),
        ("operator fun set(i: Int, v: Int = 0) {}", false),
        ("operator fun set(i: Int, vararg v: Int) {}", false),
    ]);
}

#[test]
fn invoke_takes_any_parameters() {
    assert_members(&[
        ("operator fun invoke() {}", true),
        ("operator fun invoke(a: Int = 0, vararg b: Int) {}", true),
        ("suspend operator fun invoke(a: Int) {}", true),
    ]);
}

/// The results `contains` and `hasNext`, `compareTo`, and an assignment
/// state or infer.
#[test]
fn a_convention_fixes_its_result_type() {
    for (signature, wanted, body) in [
        ("contains(a: Int)", "Boolean", "true"),
        ("hasNext()", "Boolean", "true"),
        ("compareTo(a: Int)", "Int", "0"),
        ("plusAssign(a: Int)", "Unit", "Unit"),
        ("remAssign(a: Int)", "Unit", "Unit"),
    ] {
        for (result, other) in [
            ("Boolean", "true"),
            ("Int", "0"),
            ("Unit", "Unit"),
            ("Long", "0L"),
            ("String", "\"\""),
        ] {
            let fits = result == wanted;
            assert_members(&[
                (
                    &format!("operator fun {signature}: {result} = {other}"),
                    fits,
                ),
                (
                    &format!("operator fun {signature}: ({result}) = {other}"),
                    fits,
                ),
                (
                    &format!("operator fun {signature}: kotlin.{result} = {other}"),
                    fits,
                ),
                (&format!("operator fun {signature} = {other}"), fits),
                (
                    &format!("operator fun {signature}: {result}? = {other}"),
                    false,
                ),
            ]);
        }
        assert_members(&[
            (
                &format!("operator fun {signature}: Box<{wanted}> = TODO()"),
                false,
            ),
            (
                &format!("operator fun {signature}: () -> {wanted} = {{ {body} }}"),
                false,
            ),
            (&format!("operator fun <T> {signature}: T = TODO()"), false),
            (
                &format!("operator fun <{wanted}> {signature}: {wanted} = TODO()"),
                false,
            ),
            (
                &format!("operator fun {signature}: Nothing = TODO()"),
                false,
            ),
            (&format!("operator fun {signature} = this"), false),
            // What doesn't resolve may be anything.
            (&format!("operator fun {signature}: Missing = TODO()"), true),
            (&format!("operator fun {signature} = missing()"), true),
        ]);
    }
}

/// A block body with no result type returns `Unit`.
#[test]
fn an_omitted_result_of_a_block_body_is_unit() {
    assert_members(&[
        ("operator fun plusAssign(a: Int) { }", true),
        ("operator fun compareTo(a: Int) { }", false),
        ("operator fun hasNext() { }", false),
        ("abstract operator fun contains(a: Int)", false),
        ("operator fun <T> compareTo(a: T) where T : V { }", false),
    ]);
}

#[test]
fn a_typealias_is_read_as_what_it_names() {
    assert_members(&[
        ("operator fun compareTo(a: Int): Whole = 0", true),
        ("operator fun contains(a: Int): Flag = true", true),
        ("operator fun plusAssign(a: Int): Done {}", true),
        ("operator fun compareTo(a: Int): MaybeInt = 0", false),
        ("operator fun compareTo(a: Int): Flag = true", false),
        ("operator fun plusAssign(a: Int): Action = {}", false),
    ]);
}

/// kotlinc's `isKProperty`: `KProperty<*>` must be a subtype of the second
/// parameter's type.
#[test]
fn a_delegate_convention_takes_a_property_second() {
    for (ty, takes) in [
        ("KProperty<*>", true),
        ("KProperty<Any?>", true),
        ("KProperty<out Any?>", true),
        ("KCallable<*>", true),
        ("KAnnotatedElement", true),
        ("kotlin.reflect.KProperty<*>", true),
        ("Any", true),
        ("Any?", true),
        ("KProperty<Any>", false),
        ("KProperty<Int>", false),
        ("KProperty<Int?>", false),
        ("KCallable<String>", false),
        ("KProperty0<*>", false),
        ("KFunction<*>", false),
        ("V", false),
        ("Int", false),
        ("String", false),
        ("(Int) -> Int", false),
        ("Action", false),
        // Nothing is known about it.
        ("Missing", true),
    ] {
        assert_members(&[
            (
                &format!("operator fun getValue(a: Any?, p: {ty}) = 1"),
                takes,
            ),
            (
                &format!("operator fun setValue(a: Any?, p: {ty}, v: Int) {{}}"),
                takes,
            ),
            (
                &format!("operator fun provideDelegate(a: Any?, p: {ty}) = 1"),
                takes,
            ),
        ]);
    }
    assert_members(&[("operator fun <P> getValue(a: Any?, p: P) = 1", false)]);
}

#[test]
fn a_property_argument_uses_the_class_that_any_names() {
    let project = Project::new(
        &[
            REFLECT,
            "package other\nclass Any",
            "package kotlin.reflect\nclass Trap { interface KProperty<out T> }",
        ],
        "import kotlin.reflect.KProperty\n\
         typealias MaybeAny = kotlin.Any?\n\
         typealias NonNullAny = kotlin.Any\n\
         class C {\n\
             class Any\n\
             «operator» fun getValue(a: kotlin.Any?, p: KProperty<Any?>) = 1\n\
             «operator» fun setValue(a: kotlin.Any?, p: KProperty<out other.Any?>, v: Int) {}\n\
             operator fun provideDelegate(a: kotlin.Any?, p: KProperty<kotlin.Any?>) = 1\n\
         }\n\
         class D {\n\
             «operator» fun <Any> getValue(a: kotlin.Any?, p: KProperty<Any?>) = 1\n\
             «operator» fun setValue(a: kotlin.Any?, p: kotlin.reflect.Trap.KProperty<*>, v: Int) {}\n\
             operator fun provideDelegate(a: kotlin.Any?, p: KProperty<MaybeAny>) = 1\n\
         }\n\
         class E {\n\
             «operator» fun provideDelegate(a: kotlin.Any?, p: KProperty<NonNullAny>) = 1\n\
         }",
    );
    assert_eq!(
        project.expect(KInapplicableOperatorModifier),
        [
            ["getValue"],
            ["setValue"],
            ["getValue"],
            ["setValue"],
            ["provideDelegate"]
        ]
    );
}

#[test]
fn a_delegate_convention_takes_plain_parameters_and_does_not_suspend() {
    for (name, value, body) in [
        ("getValue", "", "= 1"),
        ("setValue", ", v: Int", "{}"),
        ("provideDelegate", "", "= 1"),
    ] {
        assert_members(&[
            (
                &format!("operator fun {name}(a: Any?, p: KProperty<*>{value}) {body}"),
                true,
            ),
            (
                &format!("suspend operator fun {name}(a: Any?, p: KProperty<*>{value}) {body}"),
                false,
            ),
            (
                &format!("operator fun {name}(a: Any? = null, p: KProperty<*>{value}) {body}"),
                false,
            ),
            (&format!("operator fun {name}(a: Any?) {body}"), false),
        ]);
    }
    assert_members(&[
        ("operator fun setValue(a: Any?, p: KProperty<*>) {}", false),
        (
            "operator fun setValue(a: Any?, p: KProperty<*>, vararg v: Int) {}",
            false,
        ),
        // `provideDelegate` never took more, whatever the version.
        (
            "operator fun provideDelegate(a: Any?, p: KProperty<*>, v: Int) = 1",
            false,
        ),
    ]);
}

/// kotlinc only warns about a parameter too many before 2.4, where
/// `ForbidGetSetValueWithTooManyParameters` takes effect.
#[test]
fn a_delegate_accessor_with_too_many_parameters_is_judged_from_2_4() {
    let accessors = |applicable| {
        [
            (
                "operator fun V.getValue(a: Any?, p: KProperty<*>, x: Int) = 1",
                applicable,
            ),
            (
                "operator fun V.setValue(a: Any?, p: KProperty<*>, v: Int, x: Int) {}",
                applicable,
            ),
        ]
    };
    assert_declarations(&["-language-version", "2.3"], &accessors(true));
    assert_declarations(&["-language-version", "2.4"], &accessors(false));
}

#[test]
fn equals_overrides_the_one_of_any() {
    assert_members(&[
        ("override operator fun equals(other: Any?) = true", true),
        ("operator fun equals(other: kotlin.Any?) = true", true),
        ("operator fun equals(other: Missing) = true", true),
        ("operator fun equals(other: Any) = true", false),
        ("operator fun equals(other: V) = true", false),
        ("operator fun equals(other: Int?) = true", false),
        ("operator fun equals(other: () -> Unit) = true", false),
        ("operator fun <T> equals(other: T) = true", false),
        ("operator fun equals() = true", false),
        ("operator fun equals(a: Any?, b: Any?) = true", false),
        ("operator fun V.equals(other: Any?) = true", false),
    ]);
    assert_declarations(
        &[],
        &[
            ("operator fun V.equals(other: Any?) = true", false),
            ("operator fun equals(other: Any?) = true", false),
            ("fun f() { operator fun equals(other: Any?) = true }", false),
            ("object O { operator fun equals(other: V) = true }", false),
            // A value class can declare a typed `equals`.
            (
                "value class N(val v: Int) { operator fun equals(other: N) = true }",
                true,
            ),
        ],
    );
}

/// Before 2.5 kotlinc only warns in an enum entry or an object expression
/// (`ForbidOperatorEqualsInEnumEntriesAndAnonymousObjects`).
#[test]
fn equals_of_an_anonymous_class_is_judged_from_2_5() {
    let cases = |applicable| {
        [
            (
                "enum class E { A { operator fun equals(other: V) = true } }",
                applicable,
            ),
            (
                "val o = object { operator fun equals(other: V) = true }",
                applicable,
            ),
        ]
    };
    assert_declarations(&["-language-version", "2.4"], &cases(true));
    assert_declarations(&["-language-version", "2.5"], &cases(false));
    let named = [(
        "enum class E { A; operator fun equals(other: V) = true }",
        false,
    )];
    assert_declarations(&["-language-version", "2.4"], &named);
}

/// What a step returns is assigned back to the variable it steps.
#[test]
fn a_step_returns_a_subtype_of_its_receiver() {
    for name in ["inc", "dec"] {
        assert_declarations(
            &[],
            &[
                (&format!("operator fun V.{name}(): V = this"), true),
                (&format!("operator fun V.{name}(): W = W()"), true),
                (&format!("operator fun V.{name}() = this"), true),
                (&format!("operator fun V.{name}() = W()"), true),
                (&format!("operator fun W.{name}(): V = this"), false),
                (&format!("operator fun W.{name}() = V()"), false),
                (&format!("operator fun V.{name}(): Int = 1"), false),
                (&format!("operator fun V.{name}() = 1"), false),
                (&format!("operator fun V.{name}() {{}}"), false),
                (&format!("operator fun V.{name}(): V? = this"), false),
                (&format!("operator fun V?.{name}(): V? = this"), true),
                (&format!("operator fun V?.{name}(): V = V()"), true),
                (&format!("operator fun V.{name}(): Nothing = TODO()"), true),
                (&format!("operator fun V.{name}(by: Int): V = this"), true),
                (
                    &format!("operator fun Box<V>.{name}(): Box<V> = this"),
                    true,
                ),
                // Nothing is known about one of the two types.
                (&format!("operator fun Missing.{name}(): V = V()"), true),
                (&format!("operator fun V.{name}(): Missing = TODO()"), true),
                (&format!("operator fun V.{name}() = missing()"), true),
                (&format!("operator fun Action.{name}(): V = V()"), true),
                (&format!("operator fun V.{name}(): () -> V = TODO()"), true),
            ],
        );
    }
}

/// The receiver of a member extension is its receiver type, and a member
/// that overrides a step states its own result.
#[test]
fn a_step_is_judged_by_its_own_receiver_and_result() {
    let base = "open class P { open operator fun inc(): P = P() }";
    for (declaration, applicable) in [
        ("class R { operator fun Int.inc(): R = this }", false),
        ("class R { operator fun Int.inc(): Int = this }", true),
        ("class R { operator fun R.dec(): Int = 1 }", false),
        ("object O { operator fun inc(): O = this }", true),
        ("object O { operator fun dec(): V = V() }", false),
        ("interface I { operator fun inc(): I }", true),
        ("interface I { operator fun dec(): V }", false),
        (
            "value class N(val v: Int) { operator fun inc(): N = this }",
            true,
        ),
        ("class G<T> { operator fun dec() = G<T>() }", true),
        (
            "class Q : P() { override operator fun inc(): Q = this }",
            true,
        ),
        (
            "class Q : P() { override operator fun inc(): P = this }",
            false,
        ),
        // Without the modifier the override is no operator of its own.
        ("class Q : P() { override fun inc(): P = this }", true),
    ] {
        // The expected range is the first modifier, so `base` comes last.
        assert_declarations(&[], &[(&format!("{declaration}\n{base}"), applicable)]);
    }
}

#[test]
fn a_step_of_a_type_parameter_returns_that_parameter() {
    assert_declarations(
        &[],
        &[
            ("operator fun <T> T.inc(): T = this", true),
            ("operator fun <T> T?.inc(): T? = this", true),
            ("operator fun <T> T.inc(): T? = this", false),
            ("operator fun <T> T.inc(): V = V()", false),
            ("operator fun <T> T.inc(): V? = V()", false),
            ("operator fun <T> V.inc(): T? = TODO()", false),
            ("operator fun <T : V> V.inc(): T = TODO()", true),
            ("operator fun <T> T.inc(): Nothing = TODO()", true),
        ],
    );
}

/// A member's receiver is its class, one a body declares being unknown.
#[test]
fn a_member_step_returns_a_subtype_of_its_class() {
    assert_declarations(
        &[],
        &[
            ("class C { operator fun inc(): C = this }", true),
            ("class C { operator fun inc() = this }", true),
            ("class C { operator fun inc(): C? = this }", false),
            ("class C { operator fun inc(): V = V() }", false),
            (
                "class C { inner class D { operator fun inc(): D = this } }",
                true,
            ),
            (
                "class C { inner class D { operator fun inc(): C = C() } }",
                false,
            ),
            ("class C<T> { operator fun inc(): C<T> = this }", true),
            (
                "class C { companion object { operator fun inc(): C = C() } }",
                false,
            ),
            ("fun f() { class L { operator fun inc(): L = this } }", true),
            ("fun f() { class L { operator fun inc(): V = V() } }", true),
        ],
    );
}

/// The receiver of an anonymous object's member is that object, and no
/// class around it.
#[test]
fn a_step_of_an_anonymous_object_is_not_judged_by_the_class_around_it() {
    assert_declarations(
        &[],
        &[
            ("val o = object : V() { operator fun inc() = this }", true),
            (
                "class C { val o = object : V() { operator fun inc() = this } }",
                true,
            ),
            // No type a program can write names the object.
            (
                "class C { val o = object : V() { operator fun inc(): V = this } }",
                false,
            ),
            (
                "val o = object : V() { operator fun dec(): V? = null }",
                false,
            ),
            (
                "class C { val o = object : V() { operator fun inc() = V() } }",
                false,
            ),
            (
                "val o = object : V() { operator fun inc(): Nothing = TODO() }",
                true,
            ),
            (
                "val o = object : V() { operator fun inc(): Missing = this }",
                true,
            ),
            (
                "val o = object : V() { operator fun V.inc(): V = this }",
                true,
            ),
            (
                "class C { val f = { class L { operator fun inc(): L = this }; 1 } }",
                true,
            ),
            (
                "val o = object : V() { operator fun inc(): Nothing? = null }",
                false,
            ),
            ("val o = object : V() { operator fun inc() {} }", false),
            // An enum entry with a body is of a class without a name too.
            ("enum class E { A { operator fun inc(): Int = 1 } }", false),
            ("enum class E { A { operator fun inc(): E = this } }", false),
            ("enum class E { A { operator fun inc() = this } }", true),
        ],
    );
}

/// A later overload's body doesn't answer for an earlier one.
#[test]
fn an_inferred_result_is_that_of_its_own_declaration() {
    let project = Project::new(
        &[],
        "class C {\n    operator fun compareTo(a: Int) = 0\n    \
         «operator» fun compareTo(a: Long) = \"\"\n    \
         «operator» fun compareTo(a: String) = true\n}\n",
    );
    assert_eq!(
        project.expect(KInapplicableOperatorModifier),
        [["compareTo"], ["compareTo"]]
    );
}

#[test]
fn a_declaration_the_parser_recovers_is_judged_by_what_it_writes() {
    for source in [
        "class V\noperator fun V.() = 1",
        "operator fun",
        "class C { operator }",
        "class C { operator fun plus(a) = 1 }",
        "class C { operator fun getValue(a, p) = 1 }",
        "class C { operator fun equals(other) = true }",
        "class C { «operator» fun plus( }",
    ] {
        Project::new(&[], source).expect(KInapplicableOperatorModifier);
    }
}

/// The judgment reads other files' types and the inferred result, and so it
/// follows an edit of either.
#[test]
fn editing_a_result_type_updates_the_report() {
    let mut project = Project::new(
        &["fun step() = 1", "open class V"],
        "class W : V()\noperator fun W.compareTo(o: W) = step()\noperator fun V.inc() = W()",
    );
    project.expect(KInapplicableOperatorModifier);

    project.edit_library(0, "fun step() = \"\"");
    assert_eq!(project.findings(KInapplicableOperatorModifier).len(), 1);

    project.edit_library(0, "fun step() = 2");
    project.expect(KInapplicableOperatorModifier);

    project.edit("class W\noperator fun W.compareTo(o: W) = step()\n«operator» fun V.inc() = W()");
    project.expect(KInapplicableOperatorModifier);
}
