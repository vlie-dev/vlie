// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

package lib16

class Greeter(val name: String, val title: String? = null) {
    fun greet(greeting: String = "Hello", times: Int = 1): String = greeting + name + times

    companion object {
        val DEFAULT_NAME: String = "world"
        fun create(name: String = DEFAULT_NAME): Greeter = Greeter(name)
    }
}

fun join(first: String, second: String = "b", separator: String? = null): String =
    first + (separator ?: ",") + second

fun findName(key: String): String? = if (key.isEmpty()) null else key

fun String.shout(suffix: String = "!"): String = toUpperCase() + suffix

fun Greeter.titled(): String? = title

val String.doubled: String get() = this + this

val answer: Int = 42

var nickname: String? = null

typealias Names = List<String>

typealias Factory<T> = (String) -> T

fun names(): Names = listOf("a")

fun <T> build(factory: Factory<T>): T = factory("x")

suspend fun fetch(key: String = "k"): String? = key

class Repository {
    suspend fun load(id: Int): String = id.toString()
}
