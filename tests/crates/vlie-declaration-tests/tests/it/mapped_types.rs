// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_types::jvm_mapped_name;

/// The Kotlin specification's mapped types: a Kotlin core name and its JVM
/// counterpart denote one type. Both the read-only and the mutable Kotlin
/// name map to the same JVM name, which is what lets a Java `List` satisfy
/// either — Kotlin's own rule for a platform type.
#[test]
fn kotlin_core_names_map_to_their_jvm_counterparts() {
    assert_eq!(
        jvm_mapped_name("kotlin.Any", vlie_core::TargetPlatform::Common),
        "kotlin.Any"
    );
    assert_eq!(
        jvm_mapped_name("kotlin.collections.List", vlie_core::TargetPlatform::Jvm),
        "java.util.List"
    );
    assert_eq!(
        jvm_mapped_name(
            "kotlin.collections.MutableList",
            vlie_core::TargetPlatform::Jvm
        ),
        "java.util.List"
    );
    assert_eq!(
        jvm_mapped_name("kotlin.Any", vlie_core::TargetPlatform::Jvm),
        "java.lang.Object"
    );
    assert_eq!(
        jvm_mapped_name("kotlin.String", vlie_core::TargetPlatform::Jvm),
        "java.lang.String"
    );
    assert_eq!(
        jvm_mapped_name(
            "kotlin.collections.Iterable",
            vlie_core::TargetPlatform::Jvm
        ),
        "java.lang.Iterable"
    );
    // An unmapped name is returned unchanged — the table must never
    // silently equate two unrelated types.
    assert_eq!(
        jvm_mapped_name("com.example.List", vlie_core::TargetPlatform::Jvm),
        "com.example.List"
    );
    assert_eq!(
        jvm_mapped_name("java.util.List", vlie_core::TargetPlatform::Jvm),
        "java.util.List"
    );
}

/// A row of the mapped-type table, checked in both directions: the Kotlin
/// name maps to the JVM name on JVM and Android, stays unchanged elsewhere,
/// and the JVM name maps back to the read-only Kotlin name. Each row is its
/// own test so a failure names the row.
macro_rules! mapped_row {
    ($test:ident, $kotlin:literal, $jvm:literal $(, mutable $mutable:literal)?) => {
                #[test]
        fn $test() {
            use vlie_core::TargetPlatform;
            use vlie_metadata_kotlin::kotlin_mapped_name;
            assert_eq!(jvm_mapped_name($kotlin, TargetPlatform::Jvm), $jvm);
            assert_eq!(jvm_mapped_name($kotlin, TargetPlatform::Common), $kotlin);
            assert_eq!(kotlin_mapped_name($jvm), Some($kotlin));
            $(
                assert_eq!(jvm_mapped_name($mutable, TargetPlatform::Jvm), $jvm);
                assert_eq!(jvm_mapped_name($mutable, TargetPlatform::Common), $mutable);
                assert_ne!(kotlin_mapped_name($jvm), Some($mutable));
            )?
        }
    };
}

mapped_row!(row_any, "kotlin.Any", "java.lang.Object");
mapped_row!(row_string, "kotlin.String", "java.lang.String");
mapped_row!(
    row_char_sequence,
    "kotlin.CharSequence",
    "java.lang.CharSequence"
);
mapped_row!(row_comparable, "kotlin.Comparable", "java.lang.Comparable");
mapped_row!(row_number, "kotlin.Number", "java.lang.Number");
mapped_row!(row_throwable, "kotlin.Throwable", "java.lang.Throwable");
mapped_row!(row_cloneable, "kotlin.Cloneable", "java.lang.Cloneable");
mapped_row!(
    row_annotation,
    "kotlin.Annotation",
    "java.lang.annotation.Annotation"
);
mapped_row!(
    row_iterable,
    "kotlin.collections.Iterable",
    "java.lang.Iterable",
    mutable "kotlin.collections.MutableIterable"
);
mapped_row!(
    row_collection,
    "kotlin.collections.Collection",
    "java.util.Collection",
    mutable "kotlin.collections.MutableCollection"
);
mapped_row!(
    row_list,
    "kotlin.collections.List",
    "java.util.List",
    mutable "kotlin.collections.MutableList"
);
mapped_row!(
    row_set,
    "kotlin.collections.Set",
    "java.util.Set",
    mutable "kotlin.collections.MutableSet"
);
mapped_row!(
    row_map,
    "kotlin.collections.Map",
    "java.util.Map",
    mutable "kotlin.collections.MutableMap"
);
mapped_row!(
    row_map_entry,
    "kotlin.collections.Map.Entry",
    "java.util.Map.Entry",
    mutable "kotlin.collections.MutableMap.MutableEntry"
);
mapped_row!(
    row_iterator,
    "kotlin.collections.Iterator",
    "java.util.Iterator",
    mutable "kotlin.collections.MutableIterator"
);
mapped_row!(
    row_list_iterator,
    "kotlin.collections.ListIterator",
    "java.util.ListIterator",
    mutable "kotlin.collections.MutableListIterator"
);

/// An extension on a boxed primitive is found by its Kotlin type, for
/// every primitive the type model has.
#[test]
fn a_wrapper_class_has_the_receiver_key_of_its_primitive() {
    for primitive in vlie_type_model::PrimitiveType::ALL {
        assert_eq!(
            vlie_metadata_kotlin::receiver_key(primitive.boxed_class_name()),
            format!("kotlin.{}", primitive.kotlin_name())
        );
    }
}

#[test]
fn unmapped_jvm_name_has_no_kotlin_name() {
    use vlie_metadata_kotlin::kotlin_mapped_name;
    assert_eq!(kotlin_mapped_name("com.example.List"), None);
    assert_eq!(kotlin_mapped_name("java.util.ArrayList"), None);
}
