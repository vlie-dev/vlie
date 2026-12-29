//! tests: K08001 increment-result-smart-cast
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

open class Base {
    operator fun inc(): Derived = Derived()
    operator fun dec(): Derived = Derived()
}
class Derived : Base()

fun resultType(value: Base): Int = 0
fun resultType(value: Derived): String = "derived"
fun prefix() {
    var value = Base()
    val next: Derived = ++value
    val narrowed: Derived = value
    var other = Base()
    val previous: Derived = --other
    val narrowedOther: Derived = other
}
fun postfix() {
    var value = Base()
    val previous: Int = resultType(value++)
    val narrowed: Derived = value
    var other = Base()
    val next: Int = resultType(other--)
    val narrowedOther: Derived = other
}
