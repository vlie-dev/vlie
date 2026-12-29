//! tests: K17004 final-receiver
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
interface Named {
    val name: String?
}

class Person : Named {
    override val name: String? = null
}

open class Base {
    open val label: String? = null
}

class Leaf : Base()

object Single : Base() {
    fun read(): Int = if (label != null) label.length else 0
}

class Inside : Base() {
    fun read(): Int = if (label != null) label.length + this.label.length else 0
}

fun interfaceThroughFinalClass(person: Person): Int =
    if (person.name != null) person.name.length else 0

fun interfaceThroughTypeTest(named: Named): Int =
    if (named is Person && named.name != null) named.name.length else 0

fun openThroughFinalSubclass(leaf: Leaf): Int =
    if (leaf.label != null) leaf.label.length else 0

fun openThroughCast(base: Base): Int =
    if (base is Leaf && base.label != null) base.label.length else 0
