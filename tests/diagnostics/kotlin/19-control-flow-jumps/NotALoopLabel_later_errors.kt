//! verdict: kotlinc 2.4.20 reject h=344dc5ea51404186 NOT_A_LOOP_LABEL@7:21 INITIALIZER_TYPE_MISMATCH@8:20
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun f(c: Boolean) {
    a@ run {
        while (c) { break@a } //~ K19005 later-errors
        val x: Int = "" //~ K08001
    }
}
