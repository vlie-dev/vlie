// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun targets(a: Int, b: Int?, flag: Boolean) {
    a + a = 1 //~ K21003 operator-expression-target
    -a = 1 //~ K21003 operator-expression-target
    b!! = 1 //~ K21003 not-null-assertion-target
}

fun Int.self() {
    this = 1 //~ K21003 this-target
}

fun still(x: Int) {
    x = 1 //~ K21002
}
