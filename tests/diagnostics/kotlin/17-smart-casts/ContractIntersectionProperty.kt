//! verdict: kotlinc 2.5.0 reject h=ffb22d3c63d6a3c9 ARGUMENT_TYPE_MISMATCH@47:36
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import kotlin.contracts.*

sealed interface Status<out T : Any> {
    val value: T?
    data class Pending<out T : Any>(override val value: T? = null) : Status<T>
    sealed interface Terminal<out T : Any> : Status<T>
    data class Success<out T : Any>(override val value: T) : Terminal<T>
    data class Error<out T : Any>(override val value: T? = null) : Terminal<T>
}

@OptIn(ExperimentalContracts::class)
fun <T : Any> Status<T>.isPending(): Boolean {
    contract {
        returns(true) implies (this@isPending is Status.Pending)
        returns(false) implies (this@isPending is Status.Terminal)
    }
    return this is Status.Pending
}

@OptIn(ExperimentalContracts::class)
fun <T : Any> Status.Terminal<T>.isSuccess(): Boolean {
    contract {
        returns(true) implies (this@isSuccess is Status.Success)
        returns(false) implies (this@isSuccess is Status.Error)
    }
    return this is Status.Success
}

@OptIn(ExperimentalContracts::class)
fun <T : Any> Status<T>.isSuccess(): Boolean {
    contract { returns(true) implies (this@isSuccess is Status.Success) }
    return this is Status.Success
}

fun requireText(text: String) = text.length

fun testContract() {
    val x = Status.Pending<String>()
    if (!x.isPending() && x.isSuccess()) requireText(x.value)
}

fun testWithoutSuccess(x: Status<String>) {
    if (x.isPending()) requireText(x.value) //~ K11003 argument-type-mismatch
}
