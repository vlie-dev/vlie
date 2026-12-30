//! verdict: kotlinc 2.5.0 reject h=7fdd9272c6d8c7f2 UNRESOLVED_REFERENCE@18:23 UNSAFE_CALL@25:28
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun implication(x: Any): Int {
    val ok = x is String
    if (ok) return x.length
    return 0
}

fun alias(x: String?): Int {
    val y = x
    if (y != null) return x.length
    return 0
}

fun implicationNearMiss(x: Any): Int {
    val ok = x is String
    if (!ok) return x.length //~ K06004 false-implication
    return 0
}

fun aliasNearMiss(x: String?, other: String?): Int {
    var y = x
    y = other
    if (y != null) return x.length //~ K12004 reassigned-alias
    return 0
}
