// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class Counter {
    var value: Int = 0
    operator fun plusAssign(n: Int): Int { //~ K18002 assignment-result
        value += n
        return value
    }
}

fun count(c: Counter) {
    c += 1 //~ K18001 plus-assign
}
