//! verdict: kotlinc 2.4.20 reject h=9dff11d1e032927a UNRESOLVED_REFERENCE@44:24 UNRESOLVED_REFERENCE@52:24 UNRESOLVED_REFERENCE@61:25 UNRESOLVED_REFERENCE@71:25
//! tests: K17005 type-preserving-write
//! tests: K17005 unknown-stored-type
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun platformLambda(p: String?): Int {
    var x: String? = p
    val change = { x = System.getProperty("a") }
    if (x != null) return x.length
    change()
    return 0
}

fun platformFunction(p: String?): Int {
    var x: String? = p
    fun change() { x = System.getProperty("a") }
    if (x != null) return x.length
    change()
    return 0
}

fun platformObject(p: String?): Int {
    var x: String? = p
    val change = object {
        fun set() { x = System.getProperty("a") }
    }
    if (x != null) return x.length
    change.set()
    return 0
}

fun platformClass(p: String?): Int {
    var x: String? = p
    class Change {
        fun set() { x = System.getProperty("a") }
    }
    if (x != null) return x.length
    Change().set()
    return 0
}

fun errorLambda(p: String?): Int {
    var x: String? = p
    val change = { x = missing() } //~ K06004
    if (x != null) return x.length
    change()
    return 0
}

fun errorFunction(p: String?): Int {
    var x: String? = p
    fun change() { x = missing() } //~ K06004
    if (x != null) return x.length
    change()
    return 0
}

fun errorObject(p: String?): Int {
    var x: String? = p
    val change = object {
        fun set() { x = missing() } //~ K06004
    }
    if (x != null) return x.length
    change.set()
    return 0
}

fun errorClass(p: String?): Int {
    var x: String? = p
    class Change {
        fun set() { x = missing() } //~ K06004
    }
    if (x != null) return x.length
    Change().set()
    return 0
}
