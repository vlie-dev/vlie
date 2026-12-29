//! expect: none
//! tests: K23001 narrowed-call-argument
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun <T> same(value: T): T = value

fun f(e: Any) {
    if (e is Exception) throw same(e)
}

fun g(source: () -> Any) {
    when (val failure = source()) {
        is Exception -> throw failure
    }
}
