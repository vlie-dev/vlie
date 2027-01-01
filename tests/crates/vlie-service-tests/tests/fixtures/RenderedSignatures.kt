// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

package rendered

data class Record(var count: Int) {
    infix fun add(value: Int): Int = count + value
    operator fun plus(other: Record): Record = Record(count + other.count)
}

sealed class Choice

@JvmInline
value class Measure(val length: Int)

suspend fun Record.describe(prefix: String = "count", vararg values: Int): IntArray = values

inline fun <T> identity(value: T): T = value

tailrec fun countdown(n: Int): Int = if (n == 0) 0 else countdown(n - 1)

val <T> List<T>.tail: Int get() = size
fun IntArray.pick(): Int = size
fun Array<Int>.pick(): Int = size
fun (suspend () -> Int).runBlock(): Unit = Unit
fun takes(block: suspend Record.() -> Unit): Unit = Unit
fun Record.nonFinal(vararg xs: Int, last: String): Int = xs.size + last.length
