// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Kotlin names of the JVM classes Kotlin maps, and the one spelling
//! every table and lookup of extension receivers uses (SPC-0270).

use smol_str::{SmolStr, format_smolstr};

/// The Kotlin type a mapped JVM type is to Kotlin, its read-only form for a
/// collection, `java.util.Collection`
/// is `kotlin.collections.Collection`. `None` for a type that isn't mapped.
pub fn kotlin_mapped_name(jvm: &str) -> Option<&'static str> {
    Some(match jvm {
        "java.lang.Object" => "kotlin.Any",
        "java.lang.String" => "kotlin.String",
        "java.lang.CharSequence" => "kotlin.CharSequence",
        "java.lang.Comparable" => "kotlin.Comparable",
        "java.lang.Number" => "kotlin.Number",
        "java.lang.Throwable" => "kotlin.Throwable",
        "java.lang.Cloneable" => "kotlin.Cloneable",
        "java.lang.annotation.Annotation" => "kotlin.Annotation",
        "java.lang.Enum" => "kotlin.Enum",
        "java.lang.Iterable" => "kotlin.collections.Iterable",
        "java.util.Collection" => "kotlin.collections.Collection",
        "java.util.List" => "kotlin.collections.List",
        "java.util.Set" => "kotlin.collections.Set",
        "java.util.Map" => "kotlin.collections.Map",
        "java.util.Map.Entry" => "kotlin.collections.Map.Entry",
        "java.util.Iterator" => "kotlin.collections.Iterator",
        "java.util.ListIterator" => "kotlin.collections.ListIterator",
        _ => return None,
    })
}

/// The Kotlin type whose members and supertypes a class inherits from the
/// mapped JVM type `jvm`, the mutable form for a collection: a Java class
/// that implements `java.util.Collection` is a `MutableCollection`. `None`
/// for a type that isn't mapped.
pub fn kotlin_inherited_name(jvm: &str) -> Option<&'static str> {
    Some(match jvm {
        "java.lang.Iterable" => "kotlin.collections.MutableIterable",
        "java.util.Collection" => "kotlin.collections.MutableCollection",
        "java.util.List" => "kotlin.collections.MutableList",
        "java.util.Set" => "kotlin.collections.MutableSet",
        "java.util.Map" => "kotlin.collections.MutableMap",
        "java.util.Map.Entry" => "kotlin.collections.MutableMap.MutableEntry",
        "java.util.Iterator" => "kotlin.collections.MutableIterator",
        "java.util.ListIterator" => "kotlin.collections.MutableListIterator",
        other => return kotlin_mapped_name(other),
    })
}

/// The Kotlin type the wrapper class `jvm` of a JVM primitive is to Kotlin,
/// `kotlin.Int` for `java.lang.Integer`. `None` for any other class.
fn kotlin_boxed_name(jvm: &str) -> Option<&'static str> {
    Some(match jvm {
        "java.lang.Boolean" => "kotlin.Boolean",
        "java.lang.Byte" => "kotlin.Byte",
        "java.lang.Short" => "kotlin.Short",
        "java.lang.Integer" => "kotlin.Int",
        "java.lang.Long" => "kotlin.Long",
        "java.lang.Float" => "kotlin.Float",
        "java.lang.Double" => "kotlin.Double",
        "java.lang.Character" => "kotlin.Char",
        _ => return None,
    })
}

/// The key of the class `class`, dotted, as an extension receiver: its own
/// name, or the Kotlin name of a class Kotlin maps, the read-only one for a
/// collection. `java.lang.Integer` is `kotlin.Int`, `java.util.List`
/// `kotlin.collections.List` and `kotlin.jvm.functions.Function1`
/// `kotlin.Function1`.
///
/// The workspace's tables, the archives' and the lookups all name a receiver
/// through it, so an extension is found whichever name its source wrote.
pub fn receiver_key(class: &str) -> SmolStr {
    if let Some(mapped) = kotlin_mapped_name(class).or_else(|| kotlin_boxed_name(class)) {
        return SmolStr::new_static(mapped);
    }
    match class.strip_prefix("kotlin.jvm.functions.") {
        Some(function) => format_smolstr!("kotlin.{function}"),
        None => SmolStr::new(class),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every JVM name has the key its Kotlin name has, and a key is its own.
    #[test]
    fn a_jvm_class_has_the_key_of_its_kotlin_type() {
        for (jvm, kotlin) in [
            ("java.lang.Object", "kotlin.Any"),
            ("java.lang.String", "kotlin.String"),
            ("java.lang.Integer", "kotlin.Int"),
            ("java.lang.Character", "kotlin.Char"),
            ("java.lang.Cloneable", "kotlin.Cloneable"),
            ("java.util.List", "kotlin.collections.List"),
            ("java.util.Map.Entry", "kotlin.collections.Map.Entry"),
            ("kotlin.jvm.functions.Function2", "kotlin.Function2"),
            ("java.util.Date", "java.util.Date"),
            (
                "kotlin.collections.MutableList",
                "kotlin.collections.MutableList",
            ),
        ] {
            assert_eq!(receiver_key(jvm), kotlin);
            assert_eq!(receiver_key(kotlin), kotlin);
        }
    }
}
