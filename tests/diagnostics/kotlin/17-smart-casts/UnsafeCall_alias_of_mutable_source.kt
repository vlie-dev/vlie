//! verdict: kotlinc 2.5.0 reject h=0b14b5c25b1f9f52 UNSAFE_CALL@13:28 UNSAFE_CALL@24:28 UNSAFE_CALL@34:28 UNSAFE_CALL@42:28 ARGUMENT_TYPE_MISMATCH@133:10
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// A write to the source leaves its aliases with the old value and with what
// is known of it. The oldest alias then stands for the others.
fun take(i: Int) {}
fun takeText(s: String) {}

fun aliasWrittenByClosure(q: () -> Int?): Int {
    var s = q()
    var x = s
    val c = { x = 1 }
    if (x != null) return x.inc() //~ K12004 alias-of-mutable-source
    c()
    return 0
}

fun laterAliasWrittenByClosure(q: () -> Int?): Int {
    var s = q()
    val y = s
    var x = s
    s = q()
    val c = { x = 1 }
    if (x != null) return x.inc() //~ K12004 alias-of-mutable-source
    if (y != null) take(y)
    c()
    return 0
}

fun sourceHoldsANewValue(q: () -> Int?): Int {
    var s = q()
    val x = s
    s = q()
    if (x != null) return s.inc() //~ K12004 alias-of-mutable-source
    return 0
}

fun aliasByAssignment(p: Int?): Int {
    var x: Int? = null
    x = p
    val c = { x = 1 }
    if (x != null) return x.inc() //~ K12004 alias-of-mutable-source
    c()
    return 0
}

fun sourceWrittenByClosure(q: () -> Int?): Int {
    var s = q()
    var x = s
    val c = { s = 1 }
    if (x != null) return x.inc()
    c()
    return 0
}

fun sourceReadAfterAliasGuard(q: () -> Int?): Int {
    var s = q()
    var x = s
    val c = { s = 1 }
    if (x != null) return s.inc()
    c()
    return 0
}

fun aliasReadAfterSourceGuard(q: () -> Int?): Int {
    var s = q()
    var x = s
    val c = { x = 1 }
    if (s != null) return x.inc()
    c()
    return 0
}

fun nullStoredInSource(q: () -> Int?): Int {
    var s = q()
    var x = s
    val c = { s = null }
    if (x != null) return x.inc()
    c()
    return 0
}

fun aliasLeftAlone(q: () -> Int?): Int {
    var s = q()
    var x = s
    s = 1
    val c = { x = 1 }
    if (x != null) return x.inc()
    c()
    return 0
}

fun factsStayWithTheValue(q: () -> Int?): Int {
    var s = q()
    val x = s
    if (s == null) return 0
    s = q()
    return x.inc()
}

fun siblingsStayTogether(q: () -> Int?): Int {
    var s = q()
    val x = s
    val y = s
    s = q()
    if (x != null) return y.inc()
    return 0
}

fun oldestAliasStandsAlone(q: () -> Int?): Int {
    var s = q()
    var x = s
    val y = s
    s = q()
    val c = { x = 1 }
    if (x != null) return x.inc()
    if (y != null) {
        take(y)
        takeText(y)
        y.inc()
    }
    c()
    return 0
}

fun contradictoryNullGuard(p: Int?) {
    if (p != null) return
    if (p != null) {
        take(p)
        takeText(p)
        p.inc()
    }
    take(p) //~ K11003 null-only-argument
}

fun writeToAliasKeepsSource(p: Int?, q: () -> Int?): Int {
    var x = p
    if (x == null) return 0
    x = q()
    return p.inc()
}

fun assignmentToTypedLocal(p: Int?): Int {
    var x: Int?
    x = p
    if (x != null) return p.inc()
    return 0
}
