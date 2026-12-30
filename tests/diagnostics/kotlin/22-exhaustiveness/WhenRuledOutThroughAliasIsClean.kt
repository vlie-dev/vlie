//! verdict: kotlinc 2.4.20 accept h=52a9ab3a265356bb
//! tests: K22006 ruled-out-through-alias
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
enum class E { A, B }

class Holder(val fixed: E)

fun copy(x: E): Int {
    val y = x
    if (y == E.A) return 0
    return when (x) {
        E.B -> 1
    }
}

fun source(x: E): Int {
    val y = x
    if (x == E.A) return 0
    return when (y) {
        E.B -> 1
    }
}

fun assigned(x: E): Int {
    var m = x
    if (m == E.A) return 0
    m = x
    return when (m) {
        E.B -> 1
    }
}

fun chain(x: E): Int {
    val y = x
    val z = y
    if (z == E.A) return 0
    return when (x) {
        E.B -> 1
    }
}

fun stableProperty(h: Holder): Int {
    val copy = h.fixed
    if (copy == E.A) return 0
    return when (h.fixed) {
        E.B -> 1
    }
}

fun nullThroughAlias(x: E?): Int {
    val y = x
    if (y == null) return 0
    return when (x) {
        E.A -> 1
        E.B -> 2
    }
}

fun closureAfter(x: E, z: E): Int {
    var v = x
    if (v == E.A) return 0
    val result = when (v) {
        E.B -> 1
    }
    val write = { v = z }
    write()
    return result
}

fun capturedUnwritten(x: E) {
    var v = x
    if (v == E.A) return
    class Local {
        fun read() = when (v) {
            E.B -> 1
        }
    }
}

fun inClasses(x: E, flag: Boolean) {
    if (x == E.A) return
    if (flag == true) return
    class Local {
        fun captured() = when (x) {
            E.B -> 1
        }

        fun flags() = when (flag) {
            false -> 1
        }
    }
    val o = object {
        fun captured() = when (x) {
            E.B -> 1
        }
    }
}
