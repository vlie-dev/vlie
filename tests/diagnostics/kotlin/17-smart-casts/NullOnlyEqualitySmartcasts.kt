//! verdict: kotlinc 2.5.0 reject h=312b26391366efe1 UNSAFE_CALL@16:14 ARGUMENT_TYPE_MISMATCH@21:22 ARGUMENT_TYPE_MISMATCH@34:30 ARGUMENT_TYPE_MISMATCH@40:47
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
class Token {
    fun size() = 0
    override fun equals(other: Any?) = super.equals(other)
    override fun hashCode() = super.hashCode()
}

fun text(value: String?) {}

fun direct(token: Token?) {
    if (token == null) {
        text(token)
        token?.size()
        token.size() //~ K12004 unsafe-method-call-on-nullable
    }
    if (null == token) text(token)
    when (token) {
        null -> text(token)
        else -> text(token) //~ K11003 argument-type-mismatch
    }
}

fun compared(token: Token?, other: Token?) {
    if (other == null) {
        if (token == other) text(token)
        if (token === other) text(token)
        when (token) {
            other -> text(token)
            else -> {}
        }
    }
    if (token == other) text(token) //~ K11003 argument-type-mismatch
}

fun captured(token: Token?, param: Token?) {
    var other: Token? = param
    val write = { other = Token() }
    if (other == null && token == other) text(token) //~ K11003 argument-type-mismatch
    write()
}

fun nullWrite(token: Token?, param: Token?) {
    var other: Token? = param
    val write = { other = null }
    if (other == null && token == other) text(token)
    write()
}
