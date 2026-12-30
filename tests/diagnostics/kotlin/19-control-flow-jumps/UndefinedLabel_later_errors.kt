//! verdict: kotlinc 2.4.20 reject h=56e4e0b36ee3ae3b NOT_A_LOOP_LABEL@7:16 INITIALIZER_TYPE_MISMATCH@8:20
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun f(c: Boolean) {
    while (c) {
        if (c) break@missing //~ K19004 later-errors
        val x: Int = "" //~ K08001
    }
}
