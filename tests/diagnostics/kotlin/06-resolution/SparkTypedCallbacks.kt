//! verdict: kotlinc 2.5.0 accept h=ca572e29a6f46510
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import kotlin.reflect.KFunction1
import kotlin.reflect.KFunction2
import kotlin.reflect.KProperty0

class Named<T, R>(val name: String, val function: (T) -> R)
class Named2<T, U, R>(val name: String, val function: (T, U) -> R)
class NamedVararg<T, R>(val name: String)
fun <T, R> udf(function: KFunction1<T, R>): Named<T, R> = Named(function.name, function)
fun <T, U, R> udf(function: KFunction2<T, U, R>): Named2<T, U, R> = Named2(function.name, function)
fun <T, U, R> udf(function: KProperty0<(T, U) -> R>): Named2<T, U, R> = Named2(function.name, function.get())
@JvmName("udfVarargByte")
fun <R> udf(function: KFunction1<ByteArray, R>): NamedVararg<Byte, R> = NamedVararg(function.name)
@JvmName("udfVarargPropertyByte")
fun <R> udf(function: KProperty0<(ByteArray) -> R>): NamedVararg<Byte, R> = NamedVararg(function.name)
class Matcher<T>
inline fun <reified T> beOfType(): Matcher<Any?> = Matcher()
infix fun <T> T.should(matcher: Matcher<T>) {}
val sum: (Int, Int) -> Int = { a, b -> a + b }
val firstByte: (ByteArray) -> Byte? = { it.firstOrNull() }
fun ordinary() {
    fun increment(x: Int): Int = x + 1
    fun subtract(x: String, y: Int): Int = x.length - y
    fun first(vararg bytes: Byte): Byte? = bytes.firstOrNull()
    val a: Named<Int, Int> = udf(::increment)
    val b: Named2<String, Int, Int> = udf(::subtract)
    val c: Named2<Int, Int, Int> = udf(::sum)
    udf(::first).let {
        val name = it.name
        it should beOfType<NamedVararg<Byte, Byte?>>()
    }
    val d: NamedVararg<Byte, Byte?> = udf(::firstByte)
}
class Row(val key: String, val value: Int)
class Dataset<T>(val elements: List<T>) {
    fun show() {}
    fun collect(): List<T> = elements
    fun filter(predicate: (T) -> Boolean): Dataset<T> = Dataset(elements.filter(predicate))
}
fun <T, R> Dataset<T>.map(transform: (T) -> R): Dataset<R> = Dataset(elements.map(transform))
fun <T, R> Dataset<T>.withCached(blocking: Boolean = false, callback: Dataset<T>.() -> R): R = callback()
class Session {
    fun <T> dsOf(vararg items: T): Dataset<T> = Dataset(items.toList())
}
fun withSession(callback: Session.() -> Unit) { Session().callback() }
fun cached() = withSession {
    val rows = dsOf(1, 2, 3).map { Row(it.toString(), it) }.withCached {
        show()
        val items: List<Row> = collect()
        filter { it.value > 1 }
    }.map { it.key }.collect()
    val result: List<String> = rows
}
inline fun <T, R> Iterator<T>.transformAsSequence(transform: Sequence<T>.() -> Sequence<R>): Iterator<R> = asSequence().transform().iterator()
fun iterator() {
    val result: Iterator<Int> = listOf(1, 2).iterator().transformAsSequence { flatMap { listOf(it, it + 1) } }
}
