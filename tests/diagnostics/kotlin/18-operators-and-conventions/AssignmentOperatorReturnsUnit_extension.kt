// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class Counter {
    var value: Int = 0
}

operator fun Counter.timesAssign(n: Int): Boolean { //~ K18002 assignment-result
    value *= n
    return true
}

fun scale(c: Counter) {
    c *= 2 //~ K18001 extension
}
