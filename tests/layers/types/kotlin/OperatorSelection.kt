// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

package p

class Specific
class General
interface Left
interface Right
class Both : Left, Right

open class Base {
    open operator fun plus(o: Base): General = General()
    open operator fun get(i: Int): Base = this
}

class Derived : Base() {
    override fun plus(o: Base): General = General()
    operator fun plus(o: Derived): Specific = Specific()
    operator fun minus(o: Left): Specific = Specific()
    operator fun minus(o: Right): Specific = Specific()
    fun times(o: Derived): Specific = Specific()
}

operator fun Derived.times(o: Derived): General = General()

class Row<T>(var value: T) {
    operator fun get(column: Int): T = value
    operator fun set(column: Int, value: T) {}
}

fun selected(d: Derived, b: Base, both: Both) {
    val overridden = d + b
    val mostSpecific = d + d
    val inherited = d[0]
    val extension = d * d
    val ambiguous = d - both
    val missing = d / d
}

fun Row<String>.ofTheReceiver() {
    val read = this[0]
    val implicit = value
}

fun written(p: String?, c: Boolean) {
    var text = p
    text = "x"
    val narrowed = text
    text = p
    val declared = text
    var joined: Any = "x"
    if (c) joined = 1 else joined = "y"
    val either = joined
}
