//! verdict: kotlinc 2.4.20 reject h=ebe63b2d5b62092f NO_ELSE_IN_WHEN@4:43 NO_ELSE_IN_WHEN@9:5
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun missing(mode: LazyThreadSafetyMode) = when (mode) { //~ K22006
    LazyThreadSafetyMode.NONE -> 1
}

fun statement(mode: LazyThreadSafetyMode) {
    when (mode) { //~ K22006
        LazyThreadSafetyMode.NONE -> 1
    }
}

fun ruledOut(mode: LazyThreadSafetyMode): Int {
    if (mode == LazyThreadSafetyMode.NONE) return 0
    return when (mode) {
        LazyThreadSafetyMode.PUBLICATION -> 1
        LazyThreadSafetyMode.SYNCHRONIZED -> 2
    }
}
