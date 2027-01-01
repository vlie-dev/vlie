// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// The source of tests/fixtures/kotlin-callables.jar, compiled with
// `kotlinc Callables.kt Parts.kt MoreParts.kt -module-name callables`.
package lib.calls

typealias Names = List<String>
internal typealias HiddenNames = List<String>

class Box<T>(val item: T) {
    fun member(): T = item
    class Lid
}

fun launch(count: Int): Int = count
val version: String = "1"
internal fun internalLaunch() {}
private fun privateLaunch() {}

fun String.shout(): String = uppercase()
fun String?.orDash(): String = this ?: "-"
val String.head: Char get() = this[0]
fun <T> T.also2(block: (T) -> Unit): T = apply(block)
fun <T : Comparable<T>> T.clampTo(limit: T): T = if (this < limit) this else limit
fun Any.describe(): String = toString()
fun <T> List<T>.second(): T = this[1]
fun <T> MutableList<T>.swapEnds() {}
fun <K, V> Map.Entry<K, V>.pair(): Pair<K, V> = key to value
fun Box.Lid.open() {}
fun Names.joined(): String = joinToString()
fun (() -> Int).twice(): Int = this() + this()
fun <T> (suspend () -> T).begin() {}
fun IntArray.total(): Int = sum()
fun Array<String>.first2(): String = this[0]
fun java.util.Date.stamp(): Long = time

@JvmName("sumOfInts") fun Iterable<Int>.total(): Int = 0
@JvmName("sumOfDoubles") fun Iterable<Double>.total(): Double = 0.0
