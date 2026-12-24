// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

package p

class Sum
class Item
class V {
    operator fun plus(o: V): Sum = Sum()
    operator fun get(i: Int): Item = Item()
    operator fun contains(i: Int): Boolean = true
    operator fun inc(): V = this
}

operator fun V.unaryMinus(): Item = Item()
operator fun V.compareTo(o: V): Int = 0

fun results(a: V, b: V) {
    val sum = a + b
    val item = a[1]
    val negated = -a
    val inside = 1 !in a
    val less = a < b
    var next = a
    val before = next++
}
