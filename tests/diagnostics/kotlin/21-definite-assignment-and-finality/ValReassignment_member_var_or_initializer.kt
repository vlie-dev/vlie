//! tests: K21002 member-var-or-initializer
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
class Counter {
    var value = 0
    val start: Int
    val items = mutableListOf<Int>()

    init {
        this.start = 1
        value = start
    }

    fun bump() {
        value += 1
        value++
        items += 1
        this.items += 2
    }
}

fun write(c: Counter) {
    c.value = 2
    c.items += 3
}
