//! tests: K12016 explicit-nullable-type-arg-lv23-gate
//! verdict: kotlinc 2.4.20 accept h=2a725818bf180749 NULLABILITY_MISMATCH_BASED_ON_EXPLICIT_TYPE_ARGUMENTS_FOR_JAVA@18:21
//! language-version: 2.3
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: a/Box.java =====
package a;

public class Box {
    public static <T> T id(T value) { return value; }
}

// ===== file: usage.kt =====
import a.Box

fun explicitNullableTypeArgLv23(): Int {
    val s: String = Box.id<String?>(null) //~ K12016 explicit-nullable-type-arg-lv23-gate
    return s.length
}
