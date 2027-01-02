//! tests: K12016 extension-explicit-origin-lv23-gate
//! tests: K12016 extension-explicit-origin-near-miss
//! language-version: 2.3
//! verdict: kotlinc 2.5.0 accept h=e2f053ea96fda77e NULLABILITY_MISMATCH_BASED_ON_EXPLICIT_TYPE_ARGUMENTS_FOR_JAVA@23:5 NULLABILITY_MISMATCH_BASED_ON_EXPLICIT_TYPE_ARGUMENTS_FOR_JAVA@24:5
// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: a/Box.java =====
package a;

public class Box {
    public static <T> T id(T value) { return value; }
}

// ===== file: usage.kt =====
import a.Box

fun String.ext() {}
val String.prop: Int get() = 0
fun String?.acceptNull() {}

fun use() {
    Box.id<String?>(null).ext() //~ K12016 extension-explicit-origin
    Box.id<String?>(null).prop //~ K12016 extension-explicit-origin
    Box.id<String?>(null)?.ext()
    Box.id<String?>(null)?.prop
    Box.id<String?>(null).acceptNull()
}
