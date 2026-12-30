//! verdict: kotlinc 2.5.0 reject h=3bd2556b5639b18b UNSAFE_CALL@11:28 UNSAFE_CALL@20:28 UNSAFE_CALL@29:28
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// Every alias in a chain holds the value of the first place, and each is
// stable or not for itself.

fun lastWritten(p: Int?): Int {
    var x = p
    var y = x
    val c = { y = 1 }
    if (y != null) return y.inc() //~ K12004 alias-of-alias
    c()
    return 0
}

fun copyOfTypedCopy(p: Int?): Int {
    val x: Int? = p
    var y = x
    val c = { y = 1 }
    if (y != null) return y.inc() //~ K12004 alias-of-alias
    c()
    return 0
}

fun copyOfUnstableProvesNothing(p: Int?): Int {
    var x: Int? = p
    val c = { x = 1 }
    val y = x
    if (y != null) return x.inc() //~ K12004 alias-of-alias
    c()
    return 0
}

fun middleWritten(p: Int?): Int {
    var x = p
    val y = x
    val c = { x = 1 }
    if (y != null) return y.inc() + p.inc()
    c()
    return 0
}

fun guardedThroughLast(p: Int?): Int {
    var x = p
    val y = x
    val c = { x = 1 }
    if (y != null) return x.inc()
    c()
    return 0
}

fun copyOfUnstableStandsAlone(p: Int?): Int {
    var x = p
    val c = { x = 1 }
    val y = x
    if (y != null) return y.inc()
    c()
    return 0
}
