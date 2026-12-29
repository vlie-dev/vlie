//! verdict: kotlinc 2.4.20 reject h=24e11499b539940e BREAK_OR_CONTINUE_JUMPS_ACROSS_FUNCTION_BOUNDARY@9:17 INITIALIZER_TYPE_MISMATCH@10:20
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun plain(block: () -> Unit) = block()

fun f(c: Boolean) {
    while (c) {
        plain { continue } //~ K19011 later-errors
        val x: Int = "" //~ K08001
    }
}
