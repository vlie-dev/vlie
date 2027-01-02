// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The overload that an override's signature picks among those of its
//! supertype, seen in the visibility the override takes from it.

use crate::jvm_view::View;

#[test]
fn is_underscore_property_matches_java_getter_name() {
    let view = View::beside_java(
        &["package p; public class Base { protected boolean is_open() { return true; } }"],
        "package p\nclass Sub : Base() { override val is_open: Boolean = false }",
    );
    assert_eq!(
        view.named("Sub", "is_open"),
        [
            "protected boolean is_open()",
            "private final boolean is_open"
        ]
    );
}

/// An `override var` that writes no visibility introduces a setter as visible
/// as the `val` it overrides, and a property that writes one has written its
/// setter's.
#[test]
fn a_setter_an_override_introduces_inherits_from_the_val() {
    for (written, setter) in [
        ("", "protected void setX(int)"),
        ("public ", "public void setX(int)"),
    ] {
        let view = View::of(&format!(
            "package p\n\
             open class A {{ protected open val x: Int = 0 }}\n\
             open class B : A() {{ override var x: Int = 1 }}\n\
             class C : B() {{ {written}override var x: Int = 2 }}\n",
        ));
        assert_eq!(view.named("C", "setX"), [setter], "`{written}`");
    }
}

#[test]
fn same_file_class_shadows_kotlin_default_import_in_override_signature() {
    let view = View::of(
        "package p\n\
         class String\n\
         open class Base {\n\
             open fun take(x: kotlin.String) {}\n\
             protected open fun take(x: String) {}\n\
         }\n\
         class Sub : Base() {\n\
             override fun take(x: String) {}\n\
         }\n",
    );
    assert_eq!(view.named("Sub", "take"), ["protected void take(String)"]);
}

#[test]
fn inner_class_override_inherits_enclosing_class_type_params() {
    let view = View::of(
        "package p\n\
         open class Base<E> {\n\
             open fun f(x: Int) {}\n\
             protected open fun f(x: E) {}\n\
         }\n\
         class Outer<T : CharSequence> {\n\
             inner class Sub : Base<T>() {\n\
                 override fun f(x: T) {}\n\
             }\n\
         }\n",
    );
    assert_eq!(view.named("Outer.Sub", "f"), ["protected void f(T)"]);
}

#[test]
fn high_arity_function_erases_to_function_n() {
    let params_23 = (0..23).map(|_| "Int").collect::<Vec<_>>().join(", ");
    let view = View::of(&format!(
        "package p\n\
         open class Base {{\n\
             open fun f(x: () -> Unit) {{}}\n\
             protected open fun f(x: ({params_23}) -> Unit) {{}}\n\
         }}\n\
         class Sub : Base() {{\n\
             override fun f(x: ({params_23}) -> Unit) {{}}\n\
         }}\n"
    ));
    assert_eq!(
        view.named("Sub", "f"),
        ["protected void f(kotlin.jvm.functions.FunctionN<kotlin.Unit>)"]
    );
}
