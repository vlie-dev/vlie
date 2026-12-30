//! tests: K18002 valid-signatures
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import kotlin.reflect.KCallable
import kotlin.reflect.KProperty

typealias Sign = Int
typealias Done = Unit

open class V {
    operator fun plus(other: V): V = this
    operator fun unaryMinus(): V = this
    operator fun invoke(a: Int = 0, vararg b: Int) {}
    operator fun get(vararg i: Int): V = this
    operator fun set(i: Int = 0, value: V) {}
    operator fun contains(o: V): Boolean = true
    operator fun compareTo(o: V): Sign = 0
    operator fun plusAssign(o: V): Done {}
    operator fun inc(): W = W()
    operator fun dec() = this
    operator fun component0(): Int = 0
    operator fun getValue(a: Any?, p: KProperty<*>) = 1
    operator fun setValue(a: Any?, p: Any?, v: Int) {}
    operator fun provideDelegate(a: Any?, p: KCallable<Any?>) = this
    override operator fun equals(other: Any?): Boolean = true
}
class W : V()

operator fun V.compareTo(o: Int) = 0
operator fun V?.inc(): V = V()
operator fun <T> T.dec(): T = this
suspend operator fun V.minus(o: Int): V = this
