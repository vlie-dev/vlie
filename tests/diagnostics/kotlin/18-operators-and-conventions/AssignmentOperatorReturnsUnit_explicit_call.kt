//! tests: K18001 explicit-call
//! tests: K18001 value-operator
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class Counter {
    operator fun plusAssign(n: Int): Int = n //~ K18002 assignment-result
    operator fun minus(n: Int): Counter = this
}

fun count(c: Counter) {
    c.plusAssign(1)
    var other = c
    other -= 1
}
