//! tests: K18005 library-operators
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import java.math.BigDecimal

// A DSL's member extension, reached through the receiver of a lambda.
class Builder {
    val text = StringBuilder()
    operator fun String.unaryPlus() { text.append(this) }
}
fun build(block: Builder.() -> Unit) = Builder().apply(block)
val built = build { +"x" }

// A library class whose class file also has the bridge of an inherited
// operator.
fun ranges(i: Int, c: Char, l: Long) = i in 1..2 && c in 'a'..'z' && l in 1L until 2L

fun library(m: MutableMap<String, Int>, l: MutableList<Int>, read: List<Int>) {
    var copy = read
    copy += 1
    copy = copy + read - 1
    l += 1
    l -= read
    m["a"] = 1
    m["a"] = (m["a"] ?: 0) + 1
    m += "b" to 2
    val sum = BigDecimal.ONE + BigDecimal.TEN
    val s = "a" + 1 + null
    val shifted = 'a' + 1
}

// A type parameter's bound declares the operator.
fun <T : Comparable<T>> larger(a: T, b: T) = if (a > b) a else b

// The value goes to the last parameter of `set`.
class Grid {
    operator fun get(i: Int, vararg more: Int): String = ""
    operator fun set(i: Int, vararg more: Int, value: String) {}
}
operator fun Int.get(bit: Int): Int = this shr bit
operator fun Int.set(bit: Int, note: String = "", value: Int) {}

fun indexed(g: Grid) {
    g[1] = ""
    g[1, 2, 3] = ""
    g[1] += "x"
    1[2] = 3
}

// The receiver's type arguments decide between extensions of one name.
operator fun List<Int>.not(): Int = size
operator fun Set<Int>.not(): Int = size
fun negated(l: List<Int>) = !l

// An entry before the condition smart casts the subject.
fun entries(x: Double?, range: ClosedRange<Double>) = when (x) {
    null -> 0
    in range -> 1
    else -> 2
}

// A contract keeps the smart cast in a closure that writes the variable.
fun captured(value: Any?) {
    var x = value
    require(x is Int)
    run { x++ }
}
