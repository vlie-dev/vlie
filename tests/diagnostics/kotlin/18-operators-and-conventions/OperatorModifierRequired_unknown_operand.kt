//! tests: K18005 unknown-operand
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// An operand of an unknown type may fit after all, so Vlie reports only the
// operand. kotlinc also reports each operator that no function could take.
class V {
    operator fun plus(o: V): V = this
    fun minus(o: V): V = this
    operator fun set(i: Int, v: V) {}
    operator fun get(i: Int): V = this
}

fun unknown(a: V, b: Missing) { //~ K06001 type
    var v = a
    a + b
    b + a
    a - b
    a * b
    a..b
    a < b
    b in a
    b[1]
    b[1] = a
    a[1] = b
    a[1] += b
    v += b
    a + absent //~ K06004 unresolved-operand
}
