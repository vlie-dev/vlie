// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

package com.ex.kt

import com.ex.core.Shapes
import com.ex.util.Strings

/** A user of the model. */
data class User(val id: Long, val name: String, val email: String? = null) {
    val display: String
        get() = name.ifBlank { "anonymous" }

    fun withName(newName: String): User = copy(name = newName)

    companion object {
        const val GUEST_ID = -1L
        fun guest() = User(GUEST_ID, "guest")
    }
}

sealed class Result<out T> {
    data class Ok<T>(val value: T) : Result<T>()
    data class Err(val message: String) : Result<Nothing>()
    object Pending : Result<Nothing>()
}

enum class Color(val rgb: Int) {
    RED(0xFF0000), GREEN(0x00FF00), BLUE(0x0000FF);

    fun hex(): String = "#%06X".format(rgb)
}

interface Repository<K, V> {
    fun find(key: K): V?
    fun all(): List<V>
    fun save(value: V): V
}

class UserRepository : Repository<Long, User> {
    private val users = mutableMapOf<Long, User>()

    override fun find(key: Long): User? = users[key]

    override fun all(): List<User> = users.values.sortedBy { it.name }

    override fun save(value: User): User {
        users[value.id] = value
        return value
    }
}

fun <T, R> Result<T>.map(f: (T) -> R): Result<R> = when (this) {
    is Result.Ok -> Result.Ok(f(value))
    is Result.Err -> this
    Result.Pending -> Result.Pending
}

fun String.shout(times: Int = 1): String = uppercase().repeat(times)

data class Money(val cents: Long) : Comparable<Money> {
    operator fun plus(other: Money): Money = Money(cents + other.cents)
    override operator fun compareTo(other: Money): Int = cents.compareTo(other.cents)
}

operator fun Money.unaryMinus() = Money(-cents)

operator fun Money.get(index: Int): Char = cents.toString()[index]

fun settle(debt: Money, paid: Money): Money {
    var total = debt + paid
    if (total > debt && total[ 0 ] != '-') total += paid
    return -total
}

val emoji = "π and 😀"

object Registry {
    private val repo = UserRepository()
    var lastId = 0L
        private set

    fun register(name: String, email: String? = null): Result<User> {
        if (name.isEmpty()) return Result.Err("empty name")
        val user = repo.save(User(++lastId, name, email))
        return Result.Ok(user)
    }

    fun describe(): String {
        val names = repo.all().map { it.display }.filter { it.length > 1 }
        val shapes = Shapes().add(Shapes.UNIT).total()
        val padded = Strings.pad(names.joinToString(), 20)
        return buildString {
            append(padded)
            append(shapes)
            for ((i, n) in names.withIndex()) {
                append("$i=${n.shout()}")
            }
        }
    }
}

fun main() {
    val r = Registry.register("ann", "a@x").map { it.withName("Ann") }
    when (r) {
        is Result.Ok -> println(r.value.display)
        is Result.Err -> println(r.message)
        Result.Pending -> {}
    }
    println(Registry.describe())
    println(Color.RED.hex() + emoji)
    val lazyValue: String by lazy { "lazy" }
    println(lazyValue.let { it.length }.takeIf { it > 0 } ?: 0)
}
