//! verdict: kotlinc 2.4.20 accept h=8d784b87be4660c3
//! tests: K17005 type-preserving-write
//! tests: K17006 type-preserving-write
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun lambdaWrite(p: Int?): Int {
    var x: Int? = p
    val change = { x = 1 }
    if (x != null) {
        val copy: Int = x
        return copy.inc()
    }
    change()
    return 0
}

fun localFunctionWrite(p: Any): Int {
    var x: Any = p
    fun change() { x = "text" }
    if (x is String) return x.length
    change()
    return 0
}

fun anonymousWrite(p: Any): Int {
    var x: Any = p
    val change = object {
        fun set() { x = "text" }
    }
    if (x is String) return x.length
    change.set()
    return 0
}

fun localClassWrite(p: Int?): Int {
    var x: Int? = p
    class Change {
        fun set(n: Int) { x = n }
    }
    if (x != null) return x.inc()
    Change().set(1)
    return 0
}

fun invokeWrite(p: (() -> Int)?): Int {
    var x: (() -> Int)? = p
    val change = { x = { 1 } }
    if (x != null) return x()
    change()
    return 0
}

class Result(val length: Int)
fun execute(block: () -> Unit) { block() }
fun assertedWrite(): Int {
    var x: Result? = null
    execute { x = Result(1) }
    x!!.length
    return x.length
}

fun returnedSubtype(p: CharSequence): Int {
    var x: CharSequence = p
    fun make(): String = "value"
    val change = { x = make() }
    if (x is String) {
        val narrowed: String = x
        return narrowed.length
    }
    change()
    return 0
}

fun invokeLocalFunction(p: (() -> Int)?, replacement: () -> Int): Int {
    var x: (() -> Int)? = p
    fun change() { x = replacement }
    if (x != null) return x()
    change()
    return 0
}

fun invokeAnonymous(p: (() -> Int)?, replacement: () -> Int): Int {
    var x: (() -> Int)? = p
    val change = object {
        fun set() { x = replacement }
    }
    if (x != null) return x()
    change.set()
    return 0
}

fun invokeLocalClass(p: (() -> Int)?, replacement: () -> Int): Int {
    var x: (() -> Int)? = p
    class Change {
        fun set() { x = replacement }
    }
    if (x != null) return x()
    Change().set()
    return 0
}

fun assignmentAfterCapture(p: Int?): Int {
    var x: Int? = p
    val change = { x = 1 }
    x = 2
    change()
    return x.inc()
}
