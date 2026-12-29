// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class V {
    operator fun plus(o: V): V = o
    operator fun plusAssign(o: V): V = o //~ K18002 assignment-result
}

fun readOnly(v: V) {
    val total = V()
    total += v //~ K18001 read-only-target
}
