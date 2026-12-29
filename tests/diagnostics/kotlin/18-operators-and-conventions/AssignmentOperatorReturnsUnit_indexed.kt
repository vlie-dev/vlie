// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class V {
    operator fun plus(o: V): V = o
    operator fun minusAssign(o: V): Int = 0 //~ K18002 assignment-result
}
class Box { operator fun get(i: Int): V = V() }

fun indexed(box: Box, v: V) {
    box[0] -= v //~ K18001 indexed
}
