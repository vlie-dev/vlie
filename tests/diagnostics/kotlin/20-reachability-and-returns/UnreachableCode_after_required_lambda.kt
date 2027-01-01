//! enable: K20003
//! verdict: kotlinc 2.5.0 accept h=b3f5ea01b3adaaeb
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
import kotlin.contracts.ExperimentalContracts
import kotlin.contracts.InvocationKind
import kotlin.contracts.contract

@OptIn(ExperimentalContracts::class)
inline fun required(block: () -> Unit) {
    contract { callsInPlace(block, InvocationKind.EXACTLY_ONCE) }
    block()
}

@OptIn(ExperimentalContracts::class)
inline fun optional(block: () -> Unit) {
    contract { callsInPlace(block, InvocationKind.AT_MOST_ONCE) }
}

fun deadAfterRequired(): Int {
    required { return 1 }
    println() //~ K20003 after-required-lambda
}

fun deadInsideTry(): Int {
    try {
        required { throw IllegalStateException() }
        println() //~ K20003 after-required-lambda
    } finally {
        println()
    }
}

fun optionalReturns(): Int {
    optional { return 1 }
    return 2
}

fun requiredReturnsLocally(): Int {
    required { return@required }
    return 2
}
