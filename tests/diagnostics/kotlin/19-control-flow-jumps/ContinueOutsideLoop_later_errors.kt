//! verdict: kotlinc 2.4.20 reject h=100682e0e2cdf5b0 BREAK_OR_CONTINUE_OUTSIDE_A_LOOP@6:12 INITIALIZER_TYPE_MISMATCH@7:16
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun f(c: Boolean) {
    if (c) continue //~ K19002 later-errors
    val x: Int = "" //~ K08001
}
