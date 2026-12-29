//! verdict: kotlinc 2.4.20 reject h=6bad80c9f9b48509 NO_ELSE_IN_WHEN@12:12 NO_ELSE_IN_WHEN@19:12 NO_ELSE_IN_WHEN@27:12 NO_ELSE_IN_WHEN@36:12 NO_ELSE_IN_WHEN@46:12 NO_ELSE_IN_WHEN@55:12 NO_ELSE_IN_WHEN@63:23 NO_ELSE_IN_WHEN@67:23
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
enum class E { A, B }

class Holder(var mutable: E, val fixed: E) {
    val computed: E get() = mutable
}

fun mutableProperty(h: Holder): Int {
    if (h.mutable == E.A) return 0
    return when (h.mutable) { //~ K22006
        E.B -> 1
    }
}

fun customGetter(h: Holder): Int {
    if (h.computed == E.A) return 0
    return when (h.computed) { //~ K22006
        E.B -> 1
    }
}

fun copyOfMutableProperty(h: Holder): Int {
    val copy = h.mutable
    if (copy == E.A) return 0
    return when (h.mutable) { //~ K22006
        E.B -> 1
    }
}

fun aliasBroken(x: E, z: E): Int {
    var m = x
    if (m == E.A) return 0
    m = z
    return when (m) { //~ K22006
        E.B -> 1
    }
}

fun writtenByClosure(x: E, z: E): Int {
    var v = x
    if (v == E.A) return 0
    val write = { v = z }
    write()
    return when (v) { //~ K22006
        E.B -> 1
    }
}

fun joinedAlias(x: E, z: E, c: Boolean): Int {
    var m = x
    if (c) m = z
    if (m == E.A) return 0
    return when (x) { //~ K22006
        E.B -> 1
    }
}

fun inClasses(x: E, y: E, flag: Boolean) {
    if (x == E.A) return
    class Local {
        fun other() = when (y) { //~ K22006
            E.B -> 1
        }

        fun flags() = when (flag) { //~ K22006
            false -> 1
        }
    }
}
