//! verdict: kotlinc 2.4.20 reject h=7cfc477c22ac9861 UNSAFE_CALL@20:20
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
package companion_eq

class Status(val value: Int) {
    companion object {
        val A = Status(1)
        val B = Status(2)
    }
}

fun status(s: Status?): Int = when {
    s == Status.A -> s.value
    s == Status.A || s == Status.B -> s.value
    else -> 0
}

fun nullableRhs(s: Status?, other: Status?): Int = when {
    s == other -> s.value //~ K12004
    else -> 0
}
