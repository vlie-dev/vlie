//! verdict: kotlinc 2.4.20 reject h=c3347545f4726bd3 SMARTCAST_IMPOSSIBLE@7:44 SMARTCAST_IMPOSSIBLE@18:42 SMARTCAST_IMPOSSIBLE@30:31 SMARTCAST_IMPOSSIBLE@68:48 SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER@84:31
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun earlierObject(p: Int?): Int {
    var x: Int? = p
    if (x != null) {
        val o = object { fun read(): Int = x.inc() } //~ K17005 read-in-earlier-closure
        val change = { x = 1 }
        change()
        return o.read()
    }
    return 0
}

fun earlierClass(p: Int?): Int {
    var x: Int? = p
    if (x != null) {
        class Reader { fun read(): Int = x.inc() } //~ K17005 read-in-earlier-closure
        val change = { x = 1 }
        change()
        return Reader().read()
    }
    return 0
}

fun earlierMethod(p: Int?): Int {
    var x: Int? = p
    if (x != null) {
        val o = object {
            fun read(): Int = x.inc() //~ K17005 read-in-earlier-closure
            fun change() { x = 1 }
        }
        o.change()
        return o.read()
    }
    return 0
}

fun laterMethod(p: Int?): Int {
    var x: Int? = p
    if (x != null) {
        val o = object {
            fun change() { x = 1 }
            fun read(): Int = x.inc()
        }
        o.change()
        return o.read()
    }
    return 0
}

fun beforeCapture(p: Int?): Int {
    var x: Int? = p
    x = 2
    val y = x.inc()
    val change = { x = null }
    change()
    return y
}

fun foo(write: () -> Unit, value: Int): Int {
    write()
    return value
}
fun bar(read: () -> Int): Int = read()
fun delayedArgument(p: Int?): Int {
    var x: Int? = p
    return foo({ x = 1 }, bar { if (x != null) x.inc() else 0 }) //~ K17005 read-in-earlier-closure
}

fun twoArguments(write: () -> Unit, read: () -> Int): Int {
    write()
    return read()
}
fun orderedArguments(p: Int?): Int {
    var x: Int? = p
    return twoArguments({ x = 1 }, { if (x != null) x.inc() else 0 })
}

fun earlierInvoke(p: (() -> Int)?, replacement: () -> Int): Int {
    var x: (() -> Int)? = p
    if (x != null) {
        val o = object {
            fun read(): Int = x() //~ K17006 read-in-earlier-closure
            fun change() { x = replacement }
        }
        o.change()
        return o.read()
    }
    return 0
}
