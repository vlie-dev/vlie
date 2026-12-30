//! verdict: kotlinc 2.5.0 reject h=924e6911c487d893 ARGUMENT_TYPE_MISMATCH@11:33 ARGUMENT_TYPE_MISMATCH@19:35 ARGUMENT_TYPE_MISMATCH@28:31 ARGUMENT_TYPE_MISMATCH@36:41 ARGUMENT_TYPE_MISMATCH@44:54 ARGUMENT_TYPE_MISMATCH@53:33 ARGUMENT_TYPE_MISMATCH@65:25 ARGUMENT_TYPE_MISMATCH@72:25 ARGUMENT_TYPE_MISMATCH@79:25 ARGUMENT_TYPE_MISMATCH@86:25 ARGUMENT_TYPE_MISMATCH@93:25
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// A closure and a class member start with the aliases of the place that
// declares them. A write that can run before the body ends their identity.
fun take(i: Int) {}
fun later(b: () -> Unit): () -> Unit = b

fun writtenAfterClosure(p: Int?): Int {
    var x = p
    later { if (x != null) take(x) } //~ K11003 alias-in-closure
    x = 1
    return 0
}

fun writtenInEarlierClosure(p: Int?): Int {
    var x = p
    val c = { x = 1 }
    val d = { if (x != null) take(x) } //~ K11003 alias-in-closure
    c()
    d()
    return 0
}

fun readInPlaceAfterClosure(p: Int?): Int {
    var x = p
    val c = { x = 1 }
    run { if (x != null) take(x) } //~ K11003 alias-in-closure
    c()
    return 0
}

fun readInMember(p: Int?): Int {
    var x = p
    class Change { fun set() { x = 1 }
        fun get() { if (x != null) take(x) } } //~ K11003 alias-in-closure
    Change().set()
    return 0
}

fun readInOtherMember(p: Int?): Int {
    var x = p
    val c = { x = 1 }
    val o = object { fun get() { if (x != null) take(x) } } //~ K11003 alias-in-closure
    c()
    o.get()
    return 0
}

fun aliasInMember(p: Int?): Int {
    val o = object { fun get() { var x = p
            val c = { x = 1 }
            if (x != null) take(x) //~ K11003 alias-in-closure
            c() } }
    o.get()
    return 0
}

fun writtenSource(p: Int?, q: Int?): Int {
    var x = p
    var y = x
    x = q
    if (y != null) take(p)
    if (x != null) take(q)
    if (x != null) take(p) //~ K11003 alias-in-closure
    return 0
}

fun writtenNull(p: Int?): Int {
    var x = p
    x = null
    if (p != null) take(x) //~ K11003 alias-in-closure
    return 0
}

fun assignedToItself(p: Int?): Int {
    var x = p
    x = x
    if (x != null) take(p) //~ K11003 alias-in-closure
    return 0
}

fun writtenInPlaceClosure(p: Int?): Int {
    var x = p
    run { x = 1 }
    if (x != null) take(p) //~ K11003 alias-in-closure
    return 0
}

fun writtenInRepeatedClosure(p: Int?, l: List<Int>): Int {
    var x = p
    l.forEach { x = it }
    if (x != null) take(p) //~ K11003 alias-in-closure
    if (x != null) take(x)
    return 0
}

fun neverWritten(p: Int?): Int {
    var x = p
    later { if (x != null) take(x) }
    return 0
}

fun writtenBeforeClosure(p: Int?): Int {
    var x = p
    x = p
    later { if (x != null) take(x) }
    return 0
}

fun writtenInOtherBranch(p: Int?, b: Boolean): Int {
    var x = p
    if (b) { later { if (x != null) take(x) } } else { x = 1 }
    return 0
}

fun typedReadInMember(p: Int?): Int {
    var x: Int? = p
    class Change { fun set() { x = 1 }
        fun get() { if (x != null) take(x) } }
    Change().set()
    return 0
}

fun typedReadInClosure(p: Int?): Int {
    var x: Int? = p
    val c = { x = 1 }
    val d = { if (x != null) take(x) }
    c()
    d()
    return 0
}

fun sourceReadInMember(p: Int?): Int {
    val x = p
    val o = object { fun get() { if (x != null) take(p) } }
    o.get()
    return 0
}

fun writtenInItsOwnClosure(p: Int?): Int {
    var x = p
    val c = { x = 1; x.inc(); if (x != null) take(x) }
    c()
    return 0
}
