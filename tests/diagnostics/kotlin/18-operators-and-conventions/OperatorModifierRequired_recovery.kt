// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class V {
    fun plus(o: V): V = o
}

fun use(a: V, b: V) {
    val sum: String = a + b //~ K18005 recovery
    val s: String = 1 //~ K08001 initializer-type
}
