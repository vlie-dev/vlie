// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Members that a data class generates over inherited ones.

use std::cell::Cell;

use inheritance::KotlinDataClassInheritedMemberCheck as Check;
use vlie_analysis_inheritance_kotlin::semantic::inheritance;
use vlie_analysis_inheritance_kotlin::semantic::inheritance::class_kind::generated_overrides;
use vlie_diagnostics::DiagnosticKind::{
    KDataClassCopyOverrideDefaultValues as Defaults, KDataClassInheritedMemberConflict as Conflict,
};

use crate::case::kotlin;

#[track_caller]
fn are_clean(sources: &[&str]) {
    for source in sources {
        kotlin(source).is_clean(Check);
    }
}

#[test]
fn a_final_component_cannot_be_generated_over() {
    kotlin(
        "open class B { fun component1(): Int = 0 }
         data class «D»(val a: Int) : B()",
    )
    .reports(Check, [(Conflict, &["component1", "B"][..])]);
    kotlin(
        "open class B { fun component2(): Int = 0 }
         data class «D»(val a: Int, val b: Int) : B()",
    )
    .reports(Check, [(Conflict, &["component2", "B"][..])]);
}

#[test]
fn extra_properties_do_not_duplicate_a_component_conflict() {
    for properties in ["val a: Int", "val a: Int, val b: Int, val c: Int"] {
        kotlin(&format!(
            "open class Base {{ fun component1(): Int = 0 }}\n\
             data class «Derived»({properties}) : Base()"
        ))
        .reports(Check, [(Conflict, &["component1", "Base"][..])]);
    }
}

#[test]
fn an_open_component_is_overridden() {
    are_clean(&[
        "open class B { open operator fun component1(): Int = 0 }
         data class D(val a: Int) : B()",
        "interface B { operator fun component1(): Int }
         data class D(val a: Int) : B",
    ]);
}

#[test]
fn a_component_has_to_fit_the_type_that_it_overrides() {
    for inherited in ["String", "Nothing", "Long"] {
        kotlin(&format!(
            "interface B {{ operator fun component1(): {inherited} }}
             data class «D»(val a: Int) : B"
        ))
        .reports(Check, [(Conflict, &["component1", "B"][..])]);
    }
    // A nullable property doesn't fit a type that isn't.
    kotlin(
        "open class B { open operator fun component1(): Int = 0 }
         data class «D»(val a: Int?) : B()",
    )
    .reports(Check, [(Conflict, &["component1", "B"][..])]);
    are_clean(&[
        "interface B { operator fun component1(): Number }
         data class D(val a: Int) : B",
        "interface B { operator fun component1(): Int? }
         data class D(val a: Int) : B",
        "interface B { operator fun component1(): Any? }
         data class D(val a: Int?) : B",
    ]);
}

#[test]
fn a_component_is_compared_with_the_substituted_type() {
    kotlin(
        "interface B<T> { operator fun component1(): T }
         data class «D»(val a: Int) : B<String>",
    )
    .reports(Check, [(Conflict, &["component1", "B"][..])]);
    are_clean(&[
        "interface B<T> { operator fun component1(): T }
         data class D(val a: Int) : B<Int>",
        "interface B<T> { operator fun component1(): T }
         data class D<T>(val a: T) : B<T>",
        "interface Box<out E>
         interface B<T> { operator fun component1(): Box<T> }
         data class D(val a: Box<Int>) : B<Any>",
    ]);
}

#[test]
fn a_type_that_does_not_resolve_makes_no_conflict() {
    are_clean(&[
        "interface B { operator fun component1(): Missing }
         data class D(val a: Int) : B",
        "interface B { operator fun component1(): Int }
         data class D(val a: Missing) : B",
    ]);
}

#[test]
fn a_final_member_is_named_before_one_of_another_type() {
    for supertypes in ["I, B()", "B(), I"] {
        kotlin(&format!(
            "interface I {{ operator fun component1(): String }}
             open class B {{ fun component1(): Int = 0 }}
             data class «D»(val a: Int) : {supertypes}"
        ))
        .reports(Check, [(Conflict, &["component1", "B"][..])]);
    }
}

#[test]
fn a_component_the_class_does_not_generate_is_inherited() {
    are_clean(&[
        "open class B { fun component2(): Int = 0 }
         data class D(val a: Int) : B()",
        // Another signature is an overload.
        "open class B { fun component1(x: Int): Int = 0 }
         data class D(val a: Int) : B()",
        "open class B { private fun component1(): Int = 0 }
         data class D(val a: Int) : B()",
    ]);
}

#[test]
fn a_final_member_conflicts_wherever_it_stands_among_the_supertypes() {
    for supertypes in ["I, B()", "B(), I"] {
        kotlin(&format!(
            "interface I {{ operator fun component1(): Int }}
             open class B {{ fun component1(): Int = 0 }}
             data class «D»(val a: Int) : {supertypes}"
        ))
        .reports(Check, [(Conflict, &["component1", "B"][..])]);
    }
}

#[test]
fn an_overridable_copy_would_gain_default_values() {
    kotlin(
        "open class B { open fun copy(a: Int): B = this }
         data class «D»(val a: Int) : B()",
    )
    .reports(Check, [(Defaults, &["B"][..])]);
    kotlin(
        "interface I<T> { fun copy(a: T): Any }
         data class «D»(val a: Int) : I<Int>",
    )
    .reports(Check, [(Defaults, &["I"][..])]);
}

#[test]
fn a_final_copy_conflicts_and_would_gain_default_values() {
    kotlin(
        "open class B { fun copy(a: Int): B = this }
         data class ««D»»(val a: Int) : B()",
    )
    .reports(
        Check,
        [(Conflict, &["copy", "B"][..]), (Defaults, &["B"][..])],
    );
}

#[test]
fn a_copy_of_another_type_conflicts_and_would_gain_default_values() {
    kotlin(
        "open class B { open fun copy(a: Int): String = \"\" }
         data class ««D»»(val a: Int) : B()",
    )
    .reports(
        Check,
        [(Conflict, &["copy", "B"][..]), (Defaults, &["B"][..])],
    );
    // The class itself is a fitting type.
    kotlin(
        "interface I<T> { fun copy(a: Int): T }
         data class «D»(val a: Int) : I<D>",
    )
    .reports(Check, [(Defaults, &["I"][..])]);
}

#[test]
fn another_copy_is_an_overload() {
    are_clean(&[
        "open class B { open fun copy(a: String): B = this }
         data class D(val a: Int) : B()",
        "open class B { open fun copy(): B = this }
         data class D(val a: Int) : B()",
        "open class B { open fun copy(a: Int, b: Int): B = this }
         data class D(val a: Int) : B()",
    ]);
}

#[test]
fn each_generated_member_is_reported_on_the_class() {
    kotlin(
        "open class B {
             fun component1(): Int = 0
             fun component2(): Int = 0
             open fun copy(a: Int, b: Int): B = this
         }
         data class «««D»»»(val a: Int, val b: Int) : B()",
    )
    .reports(
        Check,
        [
            (Conflict, &["component1", "B"][..]),
            (Conflict, &["component2", "B"]),
            (Defaults, &["B"]),
        ],
    );
}

#[test]
fn a_member_the_class_writes_is_not_generated() {
    // The written member overrides the final one, which is another error.
    are_clean(&[
        "open class B { fun component1(): Int = 0 }
         data class D(val a: Int) : B() { override fun component1(): Int = 1 }",
        "open class B { open fun copy(a: Int): B = this }
         data class D(val a: Int) : B() { override fun copy(a: Int): B = this }",
    ]);
    // One of another signature leaves the generated member in place.
    kotlin(
        "open class B { open fun copy(a: Int): B = this }
         data class «D»(val a: Int) : B() { fun copy(a: String) = this }",
    )
    .reports(Check, [(Defaults, &["B"][..])]);
}

#[test]
fn the_members_of_any_stay_as_the_superclass_leaves_them() {
    // kotlinc generates no `toString`, `equals` or `hashCode` over a final one.
    are_clean(&[
        "open class B { final override fun toString(): String = \"\" }
         data class D(val a: Int) : B()",
    ]);
}

#[test]
fn an_incomplete_class_or_hierarchy_makes_no_claim() {
    are_clean(&[
        "open class B { fun component1(): Int = 0 }
         data class D(val a: Int) : B(), Missing",
        "open class B { fun component1(): Int = 0 }
         data class D(a: Int) : B()",
        "open class B { fun component1(): Int = 0 }
         data class D : B()",
        "open class B { fun component1(): Int = 0 }
         data class (val a: Int) : B()",
    ]);
}

#[test]
fn only_a_data_class_generates_members() {
    are_clean(&[
        "open class B { fun component1(): Int = 0 }
         class D(val a: Int) : B()",
        "open class B { fun component1(): Int = 0 }
         data object D : B()",
        "data class D(val a: Int)",
    ]);
}

#[test]
fn a_java_superclass_conflicts_too() {
    kotlin("data class «D»(val a: Int) : J()")
        .and_java("public class J { public final int component1() { return 0; } }")
        .reports(Check, [(Conflict, &["component1", "J"][..])]);
    kotlin("data class D(val a: Int) : J()")
        .and_java("public class J { public int component1() { return 0; } }")
        .is_clean(Check);
}

#[test]
fn a_generated_member_keeps_only_edges_no_written_one_has() {
    let overrides = |members: &[(&'static str, bool, &[usize])]| {
        generated_overrides(
            members
                .iter()
                .map(|&(name, generated, edges)| (name, generated, edges.iter().copied())),
        )
    };
    assert_eq!(overrides(&[]), []);
    assert_eq!(overrides(&[("written", false, &[0, 1])]), []);
    assert_eq!(overrides(&[("free", true, &[])]), []);
    assert_eq!(
        overrides(&[("a", true, &[2, 0]), ("b", true, &[1])]),
        [("a", vec![2, 0]), ("b", vec![1])]
    );
    // In either order of declaration.
    for members in [
        [("a", true, &[0, 1, 2][..]), ("w", false, &[1])],
        [("w", false, &[1]), ("a", true, &[0, 1, 2])],
    ] {
        assert_eq!(overrides(&members), [("a", vec![0, 2])]);
    }
    assert_eq!(overrides(&[("a", true, &[0]), ("w", false, &[0])]), []);
}

#[test]
fn a_generated_member_reads_its_own_edges_once() {
    // A class of many properties, of which one overrides something.
    for properties in [1, 3, 300] {
        let (members, edges) = (Cell::new(0), Cell::new(0));
        let declared = (0..properties).map(|index| {
            members.set(members.get() + 1);
            let overridden = if index == 0 { 0..2 } else { 0..0 };
            let counted = overridden.inspect(|_| edges.set(edges.get() + 1));
            (index, true, counted)
        });
        assert_eq!(generated_overrides(declared), [(0, vec![0, 1])]);
        assert_eq!(members.get(), properties, "{properties} properties");
        assert_eq!(edges.get(), 2, "{properties} properties");
    }
}

#[test]
fn many_generated_members_over_many_inherited_ones_are_each_reported() {
    let list = |count: usize, item: &dyn Fn(usize) -> String, separator: &str| {
        (1..=count).map(item).collect::<Vec<_>>().join(separator)
    };
    let inherited = list(60, &|i| format!("fun component{i}(): Int = 0"), "\n");
    let properties = list(60, &|i| format!("val p{i}: Int"), ", ");
    let names: Vec<String> = (1..=60).map(|i| format!("component{i}")).collect();
    let mut expected: Vec<[&str; 2]> = names.iter().map(|name| [name.as_str(), "B"]).collect();
    expected.sort_unstable();
    kotlin(&format!(
        "open class B {{ {inherited} }}
         data class {}D{}({properties}) : B()",
        "«".repeat(60),
        "»".repeat(60)
    ))
    .reports(Check, expected.iter().map(|args| (Conflict, &args[..])));
}
