// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class Counter {
    operator fun plusAssign(n: Int): Int = n //~ K18002 assignment-result
}

fun count(c: Counter) {
    c += 1 //~ K18001 recovery
    val s: String = 1 //~ K08001 initializer-type
}
