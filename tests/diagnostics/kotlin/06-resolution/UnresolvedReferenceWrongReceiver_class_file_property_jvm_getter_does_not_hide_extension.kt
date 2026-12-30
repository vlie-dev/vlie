//! tests: K06011 class-file-property-jvm-getter-does-not-hide-extension
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=8bc86211841a5119
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// ===== file: J.java =====
package r01;

public class J {
    public String getSimpleName() {
        return "java";
    }
}
// ===== file: Use.kt =====
package r01

import kotlin.reflect.KClass

internal fun KClass<*>.getSimpleName(flag: Boolean = false): String = ""
internal fun KClass<*>.isOpen(flag: Boolean = false): String = ""
internal fun Pair<String?, Int>.getFirst(): String = ""
internal fun J.getSimpleName(flag: Boolean = false): Int = 1

internal fun take(name: String) {}
internal fun takeNullable(name: String?) {}
internal fun takeBool(value: Boolean) {}

fun use(k: KClass<*>, p: Pair<String?, Int>, j: J) {
    take(k.getSimpleName())
    take(k.getSimpleName(true))
    take(k.isOpen())
    take(p.getFirst())
    take(j.getSimpleName())
    takeNullable(k.simpleName)
    takeBool(k.isOpen)
    takeNullable(p.first)
}
