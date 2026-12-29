//! verdict: kotlinc 2.4.20 reject h=fdbb75be03e483f5 NOT_A_FUNCTION_LABEL@7:16 INITIALIZER_TYPE_MISMATCH@9:16
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun f(c: Boolean) {
    here@ while (c) {
        if (c) return@here //~ K19006 later-errors
    }
    val x: Int = "" //~ K08001
}
