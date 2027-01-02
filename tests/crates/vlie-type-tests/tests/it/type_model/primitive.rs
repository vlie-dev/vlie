// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_type_model::PrimitiveType::{self, *};

/// JLS 5.1.7 and Kotlin's "Mapped types": each primitive with its wrapper,
/// its Kotlin name and the class of its arrays.
const ROWS: [(PrimitiveType, &str, &str, &str); 8] = [
    (
        Boolean,
        "java.lang.Boolean",
        "Boolean",
        "kotlin.BooleanArray",
    ),
    (Byte, "java.lang.Byte", "Byte", "kotlin.ByteArray"),
    (Short, "java.lang.Short", "Short", "kotlin.ShortArray"),
    (Int, "java.lang.Integer", "Int", "kotlin.IntArray"),
    (Long, "java.lang.Long", "Long", "kotlin.LongArray"),
    (Float, "java.lang.Float", "Float", "kotlin.FloatArray"),
    (Double, "java.lang.Double", "Double", "kotlin.DoubleArray"),
    (Char, "java.lang.Character", "Char", "kotlin.CharArray"),
];

#[test]
fn a_primitive_has_its_names_in_both_languages() {
    assert_eq!(PrimitiveType::ALL, ROWS.map(|(primitive, ..)| primitive));
    for (primitive, boxed, kotlin, array) in ROWS {
        assert_eq!(primitive.boxed_class_name(), boxed);
        assert_eq!(primitive.kotlin_name(), kotlin);
        assert_eq!(primitive.kotlin_array_class_name(), array);
        assert_eq!(PrimitiveType::from_boxed_class_name(boxed), Some(primitive));
        assert_eq!(PrimitiveType::from_kotlin_name(kotlin), Some(primitive));
    }
}

#[test]
fn a_name_of_another_class_is_no_primitive() {
    for name in [
        "Integer",
        "java.lang.Number",
        "java.lang.Void",
        "kotlin.Int",
        "",
    ] {
        assert_eq!(PrimitiveType::from_boxed_class_name(name), None, "{name}");
    }
    for name in [
        "Integer",
        "Character",
        "int",
        "kotlin.Int",
        "UInt",
        "Unit",
        "",
    ] {
        assert_eq!(PrimitiveType::from_kotlin_name(name), None, "{name}");
    }
}
