//! verdict: kotlinc 2.5.0 reject h=7940670c9d155aa7 ARGUMENT_TYPE_MISMATCH@18:17 ARGUMENT_TYPE_MISMATCH@26:17 ARGUMENT_TYPE_MISMATCH@35:18 ARGUMENT_TYPE_MISMATCH@42:27 ARGUMENT_TYPE_MISMATCH@53:25
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// An alias answers for the condition its value came from, while it holds
// that value. A mutable local with a written type never does.
fun take(i: Int) {}
class Box(val v: Int?)

fun copiesOfACondition(p: Int?): Int {
    val ok = p != null
    val k = ok
    if (k) take(p)
    var m = ok
    if (m) take(p)
    val t: Boolean = ok
    if (t) take(p)
    var u: Boolean = ok
    if (u) take(p) //~ K11003 alias-carries-condition
    return 0
}

fun copyWrittenByClosure(p: Int?): Int {
    val ok = p != null
    var m = ok
    val c = { m = true }
    if (m) take(p) //~ K11003 alias-carries-condition
    c()
    return 0
}

fun conditionOnAnUnstableAlias(p: Int?): Int {
    var x = p
    val c = { x = 1 }
    val ok = x != null
    if (ok) take(x) //~ K11003 alias-carries-condition
    c()
    return 0
}

fun typedSafeRead(b: Box?): Int {
    val n: Int? = b?.v
    if (n != null) { take(b.v) } //~ K11003 alias-carries-condition
    if (n != null) { b.v }
    return 0
}

fun propertyOfAWrittenReceiver(b0: Box): Int {
    var b: Box = b0
    val x = b.v
    if (x != null) take(b.v)
    b = Box(null)
    if (x != null) take(x)
    if (x != null) take(b.v) //~ K11003 alias-carries-condition
    return 0
}

fun copyReadBeforeClosure(p: Int?): Int {
    val ok = p != null
    var m = ok
    if (m) take(p)
    val c = { m = true }
    c()
    return 0
}

fun conditionOnAnAlias(p: Int?): Int {
    val x = p
    val ok = x != null
    if (ok) take(p)
    if (ok) take(x)
    return 0
}

fun conditionKeptByTheAlias(q: () -> Int?): Int {
    var s = q()
    val x = s
    val ok = s != null
    s = null
    if (ok) take(x)
    return 0
}

fun safeRead(b: Box?): Int {
    val n = b?.v
    if (n != null) { take(b.v); return n }
    return 0
}

fun mutableSafeRead(b: Box?): Int {
    var n = b?.v
    if (n != null) { take(b.v); return n }
    return 0
}

fun subject(p: Any): Int {
    val x = p
    return when (x) { is String -> p.length
        else -> 0 }
}
