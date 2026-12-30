//! tests: K12001 java-explicit-nullable-type-arg-strict
//! verdict: kotlinc 2.4.20 reject h=d66becbcc98ae8bb INITIALIZER_TYPE_MISMATCH@18:19
//! tests: K12016 explicit-nullable-type-arg-strict-gate
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: a/Box.java =====
package a;

public class Box {
    public static <T> T id(T value) { return value; }
}

// ===== file: usage.kt =====
import a.Box

fun explicitNullableTypeArgStrict(): Int {
    val s: String = Box.id<String?>(null) //~ K12001
    return s.length
}
