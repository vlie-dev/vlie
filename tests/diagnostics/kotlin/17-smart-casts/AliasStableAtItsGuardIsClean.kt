//! expect: none
//! verdict: kotlinc 2.5.0 accept h=7c610ae2d9cd79ed
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// Near misses of a guard on an alias that a closure writes: the type is
// written, the guard comes before the closure or reads the source, the
// closure runs in place, or the local holds no place's value.
fun take(i: Int) {}
class Mut(var v: Int?)

fun writtenType(p: Int?): Int {
    var x: Int? = p
    class Change { fun set(n: Int) { x = n } }
    if (x != null) return x.inc()
    Change().set(1)
    return 0
}

fun beforeClosure(p: Int?): Int {
    var x = p
    if (x != null) { take(x); take(p) }
    val c = { x = 1 }
    c()
    return 0
}

fun sourceGuardedBefore(p: Int?): Int {
    var x = p
    if (p == null) return 0
    val c = { x = 1 }
    val r = x.inc()
    c()
    return r
}

fun aliasGuardedBefore(p: Int?): Int {
    var x = p
    if (x == null) return 0
    val c = { x = 1 }
    val r = x.inc() + p.inc()
    c()
    return r
}

fun assignedCall(p: Int?, q: () -> Int?): Int {
    var x = p
    x = q()
    val c = { x = 1 }
    if (x != null) return x.inc()
    c()
    return 0
}

fun initializedByCall(q: () -> Int?): Int {
    var x = q()
    val c = { x = 1 }
    if (x != null) return x.inc()
    c()
    return 0
}

fun writtenInPlace(p: Int?): Int {
    var x = p
    run { x = 1 }
    if (x != null) return x.inc()
    return 0
}

fun readInPlaceBefore(p: Int?): Int {
    var x = p
    run { if (x != null) take(x) }
    val c = { x = 1 }
    c()
    return 0
}

fun assertedValue(p: Int?): Int {
    var x = p
    val c = { x = 1 }
    val r = x!!.inc()
    c()
    return r
}

fun initializedNarrow(p: Any): Int {
    if (p !is String) return 0
    var x = p
    val c = { x = "a" }
    val r = x.length
    c()
    return r
}

fun unstableSource(b: Mut): Int {
    var x = b.v
    val c = { x = 1 }
    if (x != null) return x.inc()
    c()
    return 0
}
