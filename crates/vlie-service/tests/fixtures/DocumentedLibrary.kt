// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

package documented

typealias Callback = (Int) -> Int

class Library {
    /** Integer constructor. */
    constructor(value: Int)

    /** Long constructor. */
    constructor(value: Long)

    /** Suspended member. */
    suspend fun pause(value: Int): Int = value

    /** Member extension. */
    fun String.decorate(value: Int): String = this

    /** Name of the library. */
    val name: String = "library"

    /** Integer lambda overload. */
    fun apply(value: Int, callback: (Int) -> Int): Int = callback(value)

    /** Long lambda overload. */
    fun apply(value: Long, callback: Callback): Int = callback(value.toInt())

    /** Integer suspend lambda overload. */
    fun suspended(value: Int, callback: suspend (Int) -> Int): Int = value

    /** Long suspend lambda overload. */
    fun suspended(value: Long, callback: suspend (Int) -> Int): Long = value

    /** Integer definitely non-null overload. */
    fun <T> nonNull(value: Int, arg: T & Any): T = arg

    /** Long definitely non-null overload. */
    fun <T> nonNull(value: Long, arg: T & Any): T = arg

    inner class Inner {
        /** Inner integer constructor. */
        constructor(value: Int)

        /** Inner long constructor. */
        constructor(value: Long)
    }
}

/** String extension property. */
val String.score: Int get() = length

/** Integer array extension property. */
val IntArray.score: Int get() = size

/** JVM-root function. */
fun jvmValue(): Int = 1
