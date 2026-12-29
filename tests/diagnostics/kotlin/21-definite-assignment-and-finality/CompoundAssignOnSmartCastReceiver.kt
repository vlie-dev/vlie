//! verdict: kotlinc 2.4.20 reject h=26d7afcea112ddc5 UNRESOLVED_REFERENCE@41:12 UNRESOLVED_REFERENCE@47:13 VARIABLE_EXPECTED@62:22
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
package smartcastcompound

abstract class Slot<T> {
    open operator fun plusAssign(other: T) {
        if (this is IntSlot && other is Int) this += other
    }
    open operator fun minusAssign(other: T) {
        if (this is IntSlot && other is Int) this -= other
    }
    open operator fun timesAssign(other: T) {
        if (this is IntSlot && other is Int) this *= other
    }
    open operator fun divAssign(other: T) {
        if (this is IntSlot && other is Int) this /= other
    }
    open operator fun remAssign(other: T) {
        if (this is IntSlot && other is Int) this %= other
    }
}

class IntSlot : Slot<Int>() {
    override operator fun plusAssign(other: Int) {}
    override operator fun minusAssign(other: Int) {}
    override operator fun timesAssign(other: Int) {}
    override operator fun divAssign(other: Int) {}
    override operator fun remAssign(other: Int) {}
}

fun localClassPlusAssign() {
    class LocalSlot {
        operator fun plusAssign(other: Int) {}
        fun addSelf() {
            this += 1
        }
    }
    class NoOp
    LocalSlot().addSelf()
    NoOp() += 1 //~ K21003
}

fun fnVal(): () -> Unit = {}

fun functionReceiverWithoutOperator() {
    fnVal() += 1 //~ K21003
}

fun functionReceiverWithLocalOperator() {
    fun intFn(): () -> Int = { 0 }
    operator fun (() -> Int).plusAssign(x: Int) {}
    intFn() += 1
}

open class PlusOnly {
    operator fun plus(x: Int): PlusOnly = this
}
interface Tag

fun PlusOnly.cannotAssignIntersection() {
    if (this is Tag) this += 1 //~ K21003
}
