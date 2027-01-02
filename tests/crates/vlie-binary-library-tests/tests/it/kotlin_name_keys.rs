// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_metadata_kotlin::{kotlin_inherited_name, kotlin_mapped_name, receiver_key};

/// Every mapped JVM type resolves to its read-only Kotlin name, and unmapped
/// names return `None`.
#[test]
fn kotlin_mapped_name_covers_every_jvm_mapped_type() {
    let mapped = [
        ("java.lang.Object", "kotlin.Any"),
        ("java.lang.String", "kotlin.String"),
        ("java.lang.CharSequence", "kotlin.CharSequence"),
        ("java.lang.Comparable", "kotlin.Comparable"),
        ("java.lang.Number", "kotlin.Number"),
        ("java.lang.Throwable", "kotlin.Throwable"),
        ("java.lang.Cloneable", "kotlin.Cloneable"),
        ("java.lang.annotation.Annotation", "kotlin.Annotation"),
        ("java.lang.Enum", "kotlin.Enum"),
        ("java.lang.Iterable", "kotlin.collections.Iterable"),
        ("java.util.Collection", "kotlin.collections.Collection"),
        ("java.util.List", "kotlin.collections.List"),
        ("java.util.Set", "kotlin.collections.Set"),
        ("java.util.Map", "kotlin.collections.Map"),
        ("java.util.Map.Entry", "kotlin.collections.Map.Entry"),
        ("java.util.Iterator", "kotlin.collections.Iterator"),
        ("java.util.ListIterator", "kotlin.collections.ListIterator"),
    ];
    for (jvm, kotlin) in mapped {
        assert_eq!(
            kotlin_mapped_name(jvm),
            Some(kotlin),
            "kotlin_mapped_name({jvm})"
        );
    }
    for unmapped in [
        "java.lang.Integer",
        "java.util.ArrayList",
        "java.util.Date",
        "kotlin.Any",
        "",
    ] {
        assert_eq!(
            kotlin_mapped_name(unmapped),
            None,
            "kotlin_mapped_name({unmapped}) should be None"
        );
    }
}

/// Inheriting a mapped JVM collection interface maps to the mutable Kotlin
/// collection type; non-collection mapped types fall back to `kotlin_mapped_name`.
#[test]
fn kotlin_inherited_name_prefers_mutable_collections_and_falls_back() {
    let mutable_collections = [
        ("java.lang.Iterable", "kotlin.collections.MutableIterable"),
        (
            "java.util.Collection",
            "kotlin.collections.MutableCollection",
        ),
        ("java.util.List", "kotlin.collections.MutableList"),
        ("java.util.Set", "kotlin.collections.MutableSet"),
        ("java.util.Map", "kotlin.collections.MutableMap"),
        (
            "java.util.Map.Entry",
            "kotlin.collections.MutableMap.MutableEntry",
        ),
        ("java.util.Iterator", "kotlin.collections.MutableIterator"),
        (
            "java.util.ListIterator",
            "kotlin.collections.MutableListIterator",
        ),
    ];
    for (jvm, kotlin) in mutable_collections {
        assert_eq!(
            kotlin_inherited_name(jvm),
            Some(kotlin),
            "kotlin_inherited_name({jvm})"
        );
    }
    let non_collection_mapped = [
        ("java.lang.Object", "kotlin.Any"),
        ("java.lang.String", "kotlin.String"),
        ("java.lang.CharSequence", "kotlin.CharSequence"),
        ("java.lang.Comparable", "kotlin.Comparable"),
        ("java.lang.Number", "kotlin.Number"),
        ("java.lang.Throwable", "kotlin.Throwable"),
        ("java.lang.Cloneable", "kotlin.Cloneable"),
        ("java.lang.annotation.Annotation", "kotlin.Annotation"),
        ("java.lang.Enum", "kotlin.Enum"),
    ];
    for (jvm, kotlin) in non_collection_mapped {
        assert_eq!(
            kotlin_inherited_name(jvm),
            Some(kotlin),
            "kotlin_inherited_name({jvm}) fallback"
        );
    }
    for unmapped in [
        "java.lang.Integer",
        "java.util.HashMap",
        "java.io.Serializable",
        "kotlin.collections.List",
        "",
    ] {
        assert_eq!(
            kotlin_inherited_name(unmapped),
            None,
            "kotlin_inherited_name({unmapped}) should be None"
        );
    }
}

/// Every JVM name has the key its Kotlin name has, and a key is its own.
#[test]
fn a_jvm_class_has_the_key_of_its_kotlin_type() {
    for (jvm, kotlin) in [
        ("java.lang.Object", "kotlin.Any"),
        ("java.lang.String", "kotlin.String"),
        ("java.lang.Boolean", "kotlin.Boolean"),
        ("java.lang.Byte", "kotlin.Byte"),
        ("java.lang.Short", "kotlin.Short"),
        ("java.lang.Integer", "kotlin.Int"),
        ("java.lang.Long", "kotlin.Long"),
        ("java.lang.Float", "kotlin.Float"),
        ("java.lang.Double", "kotlin.Double"),
        ("java.lang.Character", "kotlin.Char"),
        ("java.lang.Cloneable", "kotlin.Cloneable"),
        ("java.lang.Enum", "kotlin.Enum"),
        ("java.util.List", "kotlin.collections.List"),
        ("java.util.Map.Entry", "kotlin.collections.Map.Entry"),
        ("kotlin.jvm.functions.Function0", "kotlin.Function0"),
        ("kotlin.jvm.functions.Function2", "kotlin.Function2"),
        ("java.util.Date", "java.util.Date"),
        (
            "kotlin.collections.MutableList",
            "kotlin.collections.MutableList",
        ),
    ] {
        assert_eq!(receiver_key(jvm), kotlin, "receiver_key({jvm})");
        assert_eq!(receiver_key(kotlin), kotlin, "receiver_key({kotlin})");
    }
}
