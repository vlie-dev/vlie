//! tests: K12016 extension-explicit-origin-strict-gate
//! verdict: kotlinc 2.5.0 reject h=b4e5db18dfde8806 UNSAFE_CALL@21:26 UNSAFE_CALL@22:26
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
    Box.id<String?>(null).ext() //~ K12004 extension-explicit-origin-strict-gate
    Box.id<String?>(null).prop //~ K12004 extension-explicit-origin-strict-gate
    Box.id<String?>(null)?.ext()
    Box.id<String?>(null)?.prop
    Box.id<String?>(null).acceptNull()
}
