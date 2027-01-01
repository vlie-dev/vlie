//! enable: K20003
//! verdict: kotlinc 2.5.0 accept h=36cf0e3ec5e7961d
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
import kotlin.contracts.ExperimentalContracts
import kotlin.contracts.InvocationKind
import kotlin.contracts.contract

@OptIn(ExperimentalContracts::class)
inline fun <T> required(action: (T) -> Unit, value: T) {
    contract { callsInPlace(action, InvocationKind.EXACTLY_ONCE) }
    action(value)
}

fun returnFromPostponed(): Int {
    required({ return 1 }, "value")
    println() //~ K20003 after-postponed-lambda
}

fun finallyOverridesLocalReturn(): Int {
    required({
        try {
            return@required
        } finally {
            throw IllegalStateException()
        }
    }, "value")
    println() //~ K20003 after-postponed-lambda
}

fun localReturnThroughFinally(): Int {
    required({
        try {
            return@required
        } finally {
            println(it.length)
        }
    }, "value")
    return 2
}
