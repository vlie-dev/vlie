// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// A source of tests/fixtures/library-kinds.jar, compiled with
// `kotlinc Kinds.kt -jvm-target 17 -module-name kinds`.
package lib.kotlin

annotation class Mark(val note: String)

enum class Level { LOW, HIGH }

object Single {
    fun go() {}
}

@JvmInline value class Id(val raw: Int)

fun interface Act {
    fun act(times: Int)
}

interface Source<out T> {
    val first: T

    fun next(): T
}

sealed class Shape {
    class Round : Shape()
}

@JvmRecord data class Rec(val x: Int)

class Failure : Act, Throwable(), Comparable<Failure> {
    override fun act(times: Int) {}

    override fun compareTo(other: Failure): Int = 0
}

@Deprecated("Use Shape") abstract class Host<T : Any>(protected val item: T) : Act, Source<T> {
    internal constructor(item: T, count: Int) : this(item)

    lateinit var late: String

    @Deprecated("Use late") val String?.width: Int get() = 0

    private val hidden: Int = 1

    @Deprecated("Use next") fun <R : T> List<R>.convert(each: suspend (Int) -> R?): Array<out R>? = null

    private fun own() {}

    protected abstract fun make(vararg names: String)

    inner class Part

    companion object Maker
}
