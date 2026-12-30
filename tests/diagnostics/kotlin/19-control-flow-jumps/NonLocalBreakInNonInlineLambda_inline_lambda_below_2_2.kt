//! language-version: 2.1
//! verdict: kotlinc 2.4.20 reject h=abbe91a5695a6e87 UNSUPPORTED_FEATURE@12:15 BREAK_OR_CONTINUE_JUMPS_ACROSS_FUNCTION_BOUNDARY@13:17
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

inline fun now(block: () -> Unit) = block()

fun plain(block: () -> Unit) = block()

fun f(c: Boolean) {
    while (c) {
        now { break } //~ K27013 inline-break-without-opt-in
        plain { break } //~ K19010 below-2-2
    }
}
