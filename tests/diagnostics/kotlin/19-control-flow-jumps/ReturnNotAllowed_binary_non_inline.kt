//! verdict: kotlinc 2.4.20 reject h=91b3ed4c3a6c0514 RETURN_NOT_ALLOWED@6:21 RETURN_NOT_ALLOWED@10:14 RETURN_NOT_ALLOWED@14:29
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun f() {
    val x by lazy { return } //~ K19009 binary-non-inline
}

fun g() {
    Thread { return }.start() //~ K19009 binary-non-inline
}

fun h() {
    val s = sequence<Int> { return } //~ K19009 binary-non-inline
}
