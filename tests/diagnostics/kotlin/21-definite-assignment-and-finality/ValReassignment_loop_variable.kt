// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun loopVariable() {
    for (i in 0..1) {
        i = 2 //~ K21002 loop-variable
    }
}

fun catchParameter() {
    try {
        println()
    } catch (e: Exception) {
        e = Exception() //~ K21002 catch-parameter
    }
}

fun component(p: Pair<Int, Int>) {
    val (a, b) = p
    a = b //~ K21002 destructured-component
}

fun subject() {
    when (val y = 1) {
        else -> y = 2 //~ K21002 when-subject-variable
    }
}
