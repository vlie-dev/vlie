//! verdict: kotlinc 2.5.0 reject h=d0524c32cbac1d84 UNSAFE_CALL@12:23
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// A safe read of a stable property makes an alias of that property, and one
// of a mutable property makes none.
fun take(i: Int) {}
class Box(val v: Int?)
class M(var v: Int?)

fun mutableProperty(b: M?): Int {
    var n = b?.v
    if (n != null) { b.v } //~ K12004 safe-read-alias
    return 0
}

fun conditionOfAVal(b: M?): Int {
    val n = b?.v
    if (n != null) { b.v }
    return 0
}
