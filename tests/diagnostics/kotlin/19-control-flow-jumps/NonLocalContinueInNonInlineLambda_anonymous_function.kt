//! verdict: kotlinc 2.4.20 reject h=e82bffd431c38dbc BREAK_OR_CONTINUE_JUMPS_ACROSS_FUNCTION_BOUNDARY@7:25 BREAK_OR_CONTINUE_JUMPS_ACROSS_FUNCTION_BOUNDARY@8:25
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun f(c: Boolean) {
    a@ while (c) {
        val g = fun() { continue } //~ K19011 anonymous-function
        val h = fun() { continue@a } //~ K19011 anonymous-function
    }
}
