//! verdict: kotlinc 2.4.20 reject h=dca1db3000375524 UNSAFE_CALL@14:18 INITIALIZER_TYPE_MISMATCH@17:24 INITIALIZER_TYPE_MISMATCH@30:24 SMARTCAST_IMPOSSIBLE@53:33 SMARTCAST_IMPOSSIBLE@67:33
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun pick(p: String?, c: Boolean) = run {
    var x: String? = p
    val o = object { fun clear() { x = null } }
    o.clear()
    if (x == null) return@run "a"
    val copy = if (c) x else "z"
    copy
}
fun nullableCaller(p: String?): Int {
    val result = pick(p, true)
    return result.length //~ K12004 nullable-receiver
}
fun nullableResult(p: String?): String {
    val result: String = pick(p, true) //~ K12001
    return result
}

fun wider(p: Any, c: Boolean) = run {
    var x: Any = p
    val o = object { fun clear() { x = 1 } }
    o.clear()
    if (x !is String) return@run "a"
    val copy = if (c) x else "z"
    copy
}
fun widerCaller(p: Any): String {
    val result: String = wider(p, true) //~ K08001
    return result
}

fun preserved(p: Int?) = run {
    var x: Int? = p
    x = 2
    val change = { x = 1 }
    change()
    x
}
fun preservingCaller(p: Int?): Int = preserved(p).inc()

fun dependentWrite(p: Any, q: Any): Int {
    var x: Any = p
    var y: Any = q
    if (y is String) {
        val o = object {
            fun breakY() { y = 1 }
            fun setX() { x = y }
        }
        o.breakY()
        o.setX()
        if (x is String) return x.length //~ K17005 type-breaking-write
    }
    return 0
}

fun indirectWrite(p: Any, q: Any, c: Boolean): Int {
    var x: Any = p
    var y: Any = q
    val change = object { fun breakY() { y = 1 } }
    change.breakY()
    if (y is String) {
        val copy = if (c) y else ""
        val setter = object { fun setX() { x = copy } }
        setter.setX()
        if (x is String) return x.length //~ K17005 type-breaking-write
    }
    return 0
}
