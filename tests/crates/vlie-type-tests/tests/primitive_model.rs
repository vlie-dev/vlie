// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;
use vlie_type_model::PrimitiveType;

#[test]
fn boxed_class_name_matches_java_lang() {
    assert_eq!(PrimitiveType::Int.boxed_class_name(), "java.lang.Integer");
    assert_eq!(
        PrimitiveType::Char.boxed_class_name(),
        "java.lang.Character"
    );
}

#[test]
fn kotlin_array_class_name_matches_specialized_array() {
    assert_eq!(
        PrimitiveType::Int.kotlin_array_class_name(),
        "kotlin.IntArray"
    );
    assert_eq!(
        PrimitiveType::Boolean.kotlin_array_class_name(),
        "kotlin.BooleanArray"
    );
}
