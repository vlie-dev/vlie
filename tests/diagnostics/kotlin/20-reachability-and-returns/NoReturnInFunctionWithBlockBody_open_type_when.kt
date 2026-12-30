//! verdict: kotlinc 2.5.0 reject h=35165aad0b9061c4 NO_RETURN_IN_FUNCTION_WITH_BLOCK_BODY@9:1
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun partialTypeTests(a: Any): Int {
    when (a) {
        is Int -> return a
        is String -> return a.length
    }
} //~ K20001 when-not-exhaustive

fun completeTypeTests(a: Any): Int {
    when (a) {
        is Int -> return a
        is String -> return a.length
        else -> return 0
    }
}
