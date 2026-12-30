//! tests: K21001 assigned-in-try-and-catch
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun caught(s: String) {
    val x: Int
    try {
        x = s.toInt()
    } catch (e: NumberFormatException) {
        return
    }
    println(x)
}

fun inFinally() {
    val x: Int
    try {
        println()
    } finally {
        x = 1
    }
    println(x)
}
