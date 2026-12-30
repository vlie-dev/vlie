//! verdict: kotlinc 2.5.0 reject h=f77472f1bd10be54 UNSAFE_IMPLICIT_INVOKE_CALL@13:9
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class Provider {
    operator fun invoke(key: String): (() -> String)? = null
    operator fun invoke(): (() -> String) = { "" }
}

fun invokeResult(provider: Provider) {
    if (provider("") != null) {
        provider()()
        provider("")() //~ K12006 unsafe-implicit-invoke-on-nullable
    }
    val value = provider("")
    if (value != null) value()
}
