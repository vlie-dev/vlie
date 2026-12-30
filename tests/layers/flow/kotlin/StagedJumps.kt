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
