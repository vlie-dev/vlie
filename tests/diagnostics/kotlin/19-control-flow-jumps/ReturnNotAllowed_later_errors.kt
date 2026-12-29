//! verdict: kotlinc 2.4.20 reject h=5f64b17b9ec7c7ec RETURN_NOT_ALLOWED@8:13 INITIALIZER_TYPE_MISMATCH@9:16
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun later(block: () -> Unit) = block()

fun f() {
    later { return } //~ K19009 later-errors
    val x: Int = "" //~ K08001
}
