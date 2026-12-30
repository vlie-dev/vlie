//! language-version: 2.1
//! verdict: kotlinc 2.4.21 reject h=0f86c5d94febc89c UNSUPPORTED_FEATURE@12:15 BREAK_OR_CONTINUE_JUMPS_ACROSS_FUNCTION_BOUNDARY@13:17
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

inline fun now(block: () -> Unit) = block()

fun plain(block: () -> Unit) = block()

fun f(c: Boolean) {
    while (c) {
        now { continue } //~ K27013 inline-continue-without-opt-in
        plain { continue } //~ K19011 below-2-2
    }
}
