//! tests: K06004 class-file-property-jvm-getter
//! verdict: kotlinc 2.4.20 reject h=04399916cb5166a6 UNRESOLVED_REFERENCE@22:7 UNRESOLVED_REFERENCE@24:7 ARGUMENT_TYPE_MISMATCH@29:10 ARGUMENT_TYPE_MISMATCH@31:10
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// ===== file: J.java =====
package r02;

public class J {
    public int getValue() {
        return 1;
    }
}
// ===== file: Use.kt =====
package r02

import kotlin.reflect.KClass

internal fun J.getValue(flag: Boolean = false): String = ""
internal fun take(name: String) {}

fun unresolvedKotlinGetters(k: KClass<*>, p: Pair<String, Int>) {
    k.getSimpleName()
//  ^ K06004
    p.getFirst()
//  ^ K06004
}

fun propertyAndJavaGetterStillApply(k: KClass<*>, j: J) {
    take(k.simpleName)
//  ^ K11003
    take(j.getValue())
//  ^ K11003
}
