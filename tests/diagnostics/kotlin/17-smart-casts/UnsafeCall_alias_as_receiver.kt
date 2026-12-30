//! verdict: kotlinc 2.5.0 reject h=db125af696d90459 UNSAFE_CALL@12:32
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// A property read through an alias is a property of the value the alias
// holds, and names no place once the alias is unstable.
fun take(i: Int) {}
class Box(val v: Int?)

fun receiverWrittenByClosure(b: Box): Int {
    var x = b
    val c = { x = Box(1) }
    if (x.v != null) return x.v.inc() //~ K12004 alias-as-receiver
    c()
    return 0
}

fun receiverNonNull(b: Box?): Int {
    var x = b
    if (x != null) return b.v ?: 0
    return 0
}

fun propertyThroughAlias(b: Box): Int {
    val x = b
    if (x.v != null) return b.v.inc()
    return 0
}

fun beforeTheClosure(b: Box): Int {
    var x = b
    if (x.v != null) take(b.v)
    if (b.v != null) take(x.v)
    val c = { x = Box(1) }
    c()
    return 0
}

fun receiverWritten(b0: Box): Int {
    var b: Box = b0
    val k = b
    if (b.v == null) return 0
    b = Box(null)
    take(k.v)
    return 0
}

fun typedBeforeTheClosure(b: Box): Int {
    var x: Box = b
    if (x.v != null) return x.v.inc()
    val c = { x = Box(1) }
    c()
    return 0
}

fun aliasOfAProperty(b0: Box): Int {
    var b: Box = b0
    val x = b.v
    if (x == null) return 0
    b = Box(null)
    take(x)
    return 0
}

fun propertyOfAnUnstableReceiver(b0: Box): Int {
    var b: Box = b0
    val c = { b = Box(1) }
    val x = b.v
    if (x != null) take(x)
    c()
    return 0
}
