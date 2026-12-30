//! verdict: kotlinc 2.4.20 reject h=f110365874f629de NONE_APPLICABLE@23:11 NONE_APPLICABLE@24:11 UNRESOLVED_REFERENCE_WRONG_RECEIVER@25:11 NONE_APPLICABLE@43:11 NONE_APPLICABLE@44:11 UNRESOLVED_REFERENCE_WRONG_RECEIVER@45:11 UNRESOLVED_REFERENCE_WRONG_RECEIVER@46:11 NONE_APPLICABLE@63:11 NONE_APPLICABLE@64:11 UNRESOLVED_REFERENCE_WRONG_RECEIVER@65:11 NONE_APPLICABLE@70:7 NONE_APPLICABLE@71:7
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class Reader
class Writer
class Sink

open class Base {
    fun Writer.member(): Int = 0
    val Writer.prop: Int get() = 0
    open fun Writer.replaced(): Int = 0
    open val Writer.replacedProp: Int get() = 0
}

class Derived : Base() {
    fun Sink.member(): Int = 0
    val Sink.prop: Int get() = 0
    override fun Writer.replaced(): Int = 1
    override val Writer.replacedProp: Int get() = 1

    fun inside(r: Reader) {
        r.member() //~ K11003
        r.prop //~ K11003
        r.replaced() //~ K06011
    }
}

interface Left {
    fun Writer.bound(): Int = 0
    val Writer.boundProp: Int get() = 0
    fun Writer.shared(): Int
}

interface Right {
    fun Sink.bound(): Int = 0
    val Sink.boundProp: Int get() = 0
    fun Writer.shared(): Int
}

fun inherited(derived: Derived, r: Reader) {
    with(derived) {
        r.member() //~ K11003
        r.prop //~ K11003
        r.replaced() //~ K06011
        r.replacedProp //~ K06011
    }
}

fun inheritedResolves(derived: Derived, w: Writer, s: Sink) {
    with(derived) {
        w.member()
        s.member()
        w.prop
        s.prop
        w.replaced()
        w.replacedProp
    }
}

fun <T> bounded(d: T, r: Reader) where T : Left, T : Right {
    with(d) {
        r.bound() //~ K11003
        r.boundProp //~ K11003
        r.shared() //~ K06011
    }
}

fun <T> T.boundedReceiver(r: Reader) where T : Left, T : Right {
    r.bound() //~ K11003
    r.boundProp //~ K11003
}

fun <T> boundedResolves(d: T, w: Writer, s: Sink) where T : Left, T : Right {
    with(d) {
        w.bound()
        s.bound()
        w.boundProp
        s.boundProp
    }
}
