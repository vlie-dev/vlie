//! verdict: kotlinc 2.5.0 reject h=4391d52669d095ac UNSAFE_CALL@12:28 UNSAFE_CALL@21:28 UNSAFE_CALL@29:28 UNSAFE_CALL@37:28 UNSAFE_CALL@46:28 UNSAFE_CALL@57:28
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// An alias survives a join when it holds on every path, and a write on one
// path ends it.
fun take(i: Int) {}

fun untouchedInBranch(p: Int?, b: Boolean): Int {
    var x = p
    if (b) take(1)
    val c = { x = 1 }
    if (x != null) return x.inc() //~ K12004 alias-at-join
    c()
    return 0
}

fun sameSourceOnBothPaths(p: Int?, b: Boolean): Int {
    var x: Int?
    if (b) x = p else x = p
    val c = { x = 1 }
    if (x != null) return x.inc() //~ K12004 alias-at-join
    c()
    return 0
}

fun differentSources(p: Int?, q: Int?, b: Boolean): Int {
    var x: Int?
    if (b) x = p else x = q
    if (x != null) return p.inc() //~ K12004 alias-at-join
    return 0
}

fun writingPathLeaves(p: Int?, b: Boolean): Int {
    var x = p
    if (b) { x = 1; return 0 }
    val c = { x = 1 }
    if (x != null) return x.inc() //~ K12004 alias-at-join
    c()
    return 0
}

fun untouchedInLoop(p: Int?, n: Int): Int {
    var x = p
    for (i in 0..n) { take(i) }
    val c = { x = 1 }
    if (x != null) return x.inc() //~ K12004 alias-at-join
    c()
    return 0
}

fun sameSourceOnEachEntry(p: Int?, k: Int): Int {
    var x: Int? = null
    when (k) { 1 -> x = p
        2 -> x = p
        else -> x = p }
    val c = { x = 1 }
    if (x != null) return x.inc() //~ K12004 alias-at-join
    c()
    return 0
}

fun writtenOnOnePath(p: Int?, b: Boolean): Int {
    var x = p
    if (b) x = null
    val c = { x = 1 }
    if (x != null) return x.inc()
    c()
    return 0
}

fun differentSourcesStandAlone(p: Int?, q: Int?, b: Boolean): Int {
    var x: Int?
    if (b) x = p else x = q
    val c = { x = 1 }
    if (x != null) return x.inc()
    c()
    return 0
}

fun commonSource(p: Int?, b: Boolean): Int {
    var x: Int?
    if (b) x = p else x = p
    if (x != null) return p.inc()
    return 0
}

fun writtenInLoop(p: Int?, n: Int): Int {
    var x = p
    for (i in 0..n) { x = null }
    val c = { x = 1 }
    if (x != null) return x.inc()
    c()
    return 0
}

fun writtenInTry(p: Int?): Int {
    var x = p
    try { x = null } catch (e: Exception) { }
    val c = { x = 1 }
    if (x != null) return x.inc()
    c()
    return 0
}
