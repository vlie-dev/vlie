//! verdict: kotlinc 2.4.20 reject h=12643ed501be3a92 RETURN_NOT_ALLOWED@5:22 RETURN_NOT_ALLOWED@8:20 RETURN_NOT_ALLOWED@11:28
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun f(x: Int = run { return }) {} //~ K19003 parameter-default

fun g() {
    fun h(x: Int = return) {} //~ K19003 parameter-default
}

class C(val y: Int = run { return }) //~ K19003 parameter-default
