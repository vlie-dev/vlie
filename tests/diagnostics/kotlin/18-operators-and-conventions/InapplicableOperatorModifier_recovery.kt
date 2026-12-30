// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class X {
    operator fun plus(a: Int = 0): X = this //~ K18002 recovery
}

fun use(x: X) {
    val sum: X = x + 1
    val s: String = 1 //~ K08001 initializer-type
}
