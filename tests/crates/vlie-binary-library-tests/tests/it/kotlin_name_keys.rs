// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_metadata_kotlin::receiver_key;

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
