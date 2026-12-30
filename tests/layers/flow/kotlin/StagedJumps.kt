// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import kotlin.contracts.ExperimentalContracts
import kotlin.contracts.InvocationKind
import kotlin.contracts.contract

@OptIn(ExperimentalContracts::class)
inline fun once(action: () -> Unit) {
    contract { callsInPlace(action, InvocationKind.EXACTLY_ONCE) }
    action()
}

@OptIn(ExperimentalContracts::class)
inline fun optional(action: () -> Unit) {
    contract { callsInPlace(action, InvocationKind.AT_MOST_ONCE) }
}

@OptIn(ExperimentalContracts::class)
inline fun repeated(action: () -> Unit) {
    contract { callsInPlace(action, InvocationKind.AT_LEAST_ONCE) }
    action()
}

@OptIn(ExperimentalContracts::class)
inline fun unknown(action: () -> Unit) {
    contract { callsInPlace(action, InvocationKind.UNKNOWN) }
}

fun <T> defer(action: () -> T): () -> T = action

fun jumps(value: String?, stop: Nothing, flag: Boolean): Int {
    val alias = value
    val ok = alias != null
    outer@ while (flag) {
        try {
            when {
                ok && flag -> break@outer
                value?.length == 0 -> continue@outer
                else -> return value?.length ?: 0
            }
        } catch (e: Exception) {
            throw e
        } finally {
            optional { println(value) }
        }
    }
    once { if (flag) return 1 }
    repeated { println(value) }
    unknown { println(alias) }
    val later = defer { alias?.length }
    stop
    return later() ?: 0
}

fun localJumps(flag: Boolean, count: Int): Int {
    var n = count
    outer@ while (n > 0) {
        n--
        if (flag) break
        if (n == 0) continue
        once action@{
            if (n == 1) return@action
            if (n == 2) break@outer
            if (n == 3) continue@outer
            if (n == 4) break
            if (n == 5) continue
        }
    }
    fun inner(value: Int = n): Int { return value }
    return inner()
}

fun exhaustive(flag: Boolean): Int = when (flag) {
    true -> 1
    false -> 0
}

fun matchAlternatives(value: String?, transform: String.() -> Int, n: Int): Int =
    when (n) {
        value?.length ?: 0, value?.(transform)() ?: 1 -> 2
        else -> 3
    }

fun invocationCondition(flag: Boolean): Int {
    optional { return 1 }
    repeated { if (flag) return@repeated }
    return 2
}

@OptIn(ExperimentalContracts::class)
inline fun <T> required(action: (T) -> Unit, value: T) {
    contract { callsInPlace(action, InvocationKind.EXACTLY_ONCE) }
    action(value)
}

fun postponed(flag: Boolean): Int {
    required({ if (flag) return it.length }, "value")
    return 0
}

fun postponedAlwaysReturns(): Int {
    required({ return it.length }, "value")
    println()
}
