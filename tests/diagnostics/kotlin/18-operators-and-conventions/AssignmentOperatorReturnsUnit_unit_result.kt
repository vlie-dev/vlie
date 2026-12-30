//! tests: K18001 unit-result
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

typealias Nothing2 = Unit

class Counter {
    var value: Int = 0
    operator fun plusAssign(n: Int): Unit {
        value += n
    }
    operator fun minusAssign(n: Int) {
        value -= n
    }
    operator fun timesAssign(n: Int): Nothing2 {}
    operator fun divAssign(n: Int) = Unit
}

fun count(c: Counter) {
    c += 1
    c -= 1
    c *= 1
    c /= 1
}
