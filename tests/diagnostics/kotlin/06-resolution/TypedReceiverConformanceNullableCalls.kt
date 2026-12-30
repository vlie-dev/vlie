//! verdict: kotlinc 2.5.0 accept h=34ffaf9cbcad1655
//! expect: none
//! tests: K12009 nullable-iterator-extension
//! tests: K12010 nullable-component-extensions
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: Use.kt =====
class Hash {
    var hash = 0
    fun hash(arg: Any?) { hash = 31 * hash + arg.hashCode() }
}
class M { fun format(input: Int?) = input.toString() }
fun render(row: Any?): String = when (row) {
    is Int -> row.toString()
    else -> row.toString()
}
class Outer {
    class Node
    companion object {
        fun render(node: Node?): Boolean = node.containsNewline()
        private fun Node?.containsNewline(): Boolean = false
    }
}
operator fun <A> Pair<A, A>?.component1(): A? = this?.first
operator fun <A> Pair<A, A>?.component2(): A? = this?.second
fun components(p: Pair<Int, Int>?) { val (a, b) = p; println("$a$b") }
fun <T> result(d: () -> T): T = runCatching { d() }.getOrElse { throw it }
class Values
operator fun Values?.iterator(): Iterator<Int> = listOf(1).iterator()
fun iterate(values: Values?) { for (value in values) println(value) }
