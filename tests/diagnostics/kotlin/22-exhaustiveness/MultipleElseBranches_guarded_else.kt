//! expect: none
//! tests: K22002 guarded-else
//! tests: K22003 guarded-else
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun describe(value: Any, short: Boolean): String = when (value) {
    is String -> "text"
    else if short -> "other"
    is Int -> "number"
    else -> "a value of another type"
}
