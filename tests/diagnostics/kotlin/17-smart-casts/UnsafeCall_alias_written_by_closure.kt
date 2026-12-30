//! verdict: kotlinc 2.5.0 reject h=d33536bb277ee5a1 UNSAFE_CALL@13:28 UNSAFE_CALL@21:28 UNRESOLVED_REFERENCE@29:31 UNRESOLVED_REFERENCE@37:31 UNSAFE_CALL@46:14 UNSAFE_CALL@55:14 UNRESOLVED_REFERENCE@64:15 UNRESOLVED_REFERENCE@72:39 UNSAFE_CALL@81:22 UNSAFE_IMPLICIT_INVOKE_CALL@89:27 UNSAFE_CALL@97:28 UNSAFE_CALL@104:28 UNSAFE_CALL@112:28 ARGUMENT_TYPE_MISMATCH@120:29 UNSAFE_CALL@128:28
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// A local without a written type holds the value its initializer read. Once
// a closure that writes the local is entered, a guard on the local proves
// nothing, also when each write keeps the type.
fun take(i: Int) {}
class Box(val v: Int?)

fun localClass(p: Int?): Int {
    var x = p
    class Change { fun set(n: Int) { x = n } }
    if (x != null) return x.inc() //~ K12004 alias-written-by-closure
    Change().set(1)
    return 0
}

fun lambda(p: Int?): Int {
    var x = p
    val c = { x = 1 }
    if (x != null) return x.inc() //~ K12004 alias-written-by-closure
    c()
    return 0
}

fun localFunction(p: Any): Int {
    var x = p
    fun c() { x = "t" }
    if (x is String) return x.length //~ K06004 alias-written-by-closure
    c()
    return 0
}

fun anonymousObject(p: Any): Int {
    var x = p
    val c = object { fun set() { x = "t" } }
    if (x is String) return x.length //~ K06004 alias-written-by-closure
    c.set()
    return 0
}

fun asserted(p: Int?): Int {
    var x = p
    val c = { x = 1 }
    x!!
    val r = x.inc() //~ K12004 alias-written-by-closure
    c()
    return r
}

fun elvis(p: Int?): Int {
    var x = p
    val c = { x = 1 }
    x ?: return 0
    val r = x.inc() //~ K12004 alias-written-by-closure
    c()
    return r
}

fun cast(p: Any): Int {
    var x = p
    val c = { x = "a" }
    x as String
    val r = x.length //~ K06004 alias-written-by-closure
    c()
    return r
}

fun whenSubject(p: Any): Int {
    var x = p
    val c = { x = "a" }
    val r = when (x) { is String -> x.length //~ K06004 alias-written-by-closure
        else -> 0 }
    c()
    return r
}

fun safeCall(p: String?): Int {
    var x = p
    val c = { x = "a" }
    x?.let { return x.length } //~ K12004 alias-written-by-closure
    c()
    return 0
}

fun implicitInvoke(p: (() -> Int)?): Int {
    var x = p
    val c = { x = { 1 } }
    if (x != null) return x() //~ K12006 alias-written-by-closure
    c()
    return 0
}

fun closureInOneBranch(p: Int?, b: Boolean): Int {
    var x = p
    if (b) { val c = { x = 1 }; c() }
    if (x != null) return x.inc() //~ K12004 alias-written-by-closure
    return 0
}

fun stableProperty(b: Box): Int {
    var x = b.v
    val c = { x = 1 }
    if (x != null) return x.inc() //~ K12004 alias-written-by-closure
    c()
    return 0
}

fun Int?.receiver(): Int {
    var x = this
    val c = { x = 1 }
    if (x != null) return x.inc() //~ K12004 alias-written-by-closure
    c()
    return 0
}

fun implicitParameter(l: List<Int?>) {
    l.forEach { var x = it
        val c = { x = 1 }
        if (x != null) take(x) //~ K11003 alias-written-by-closure
        c() }
}

fun assignedPlace(p: Int?, q: Int?): Int {
    var x = p
    x = q
    val c = { x = 1 }
    if (x != null) return x.inc() //~ K12004 alias-written-by-closure
    c()
    return 0
}
