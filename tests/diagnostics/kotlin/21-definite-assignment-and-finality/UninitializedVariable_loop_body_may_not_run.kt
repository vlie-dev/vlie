// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun whileBody(c: Boolean) {
    var x: Int
    while (c) {
        x = 1
    }
    println(x) //~ K21001 loop-body-may-not-run
}

fun forBody(items: IntArray) {
    var x: Int
    for (item in items) {
        x = item
    }
    println(x) //~ K21001 loop-body-may-not-run
}

fun doWhileBody(c: Boolean) {
    var x: Int
    do {
        x = 1
    } while (c)
    println(x)
}
