//! tests: K06011 invariant-inner-extension-receivers
//! verdict: kotlinc 2.4.20 reject h=c81887e8ffabc694 UNRESOLVED_REFERENCE_WRONG_RECEIVER@29:43 UNRESOLVED_REFERENCE_WRONG_RECEIVER@32:45 UNRESOLVED_REFERENCE_WRONG_RECEIVER@36:52 UNRESOLVED_REFERENCE_WRONG_RECEIVER@49:43
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

interface Amount
class Money : Amount
open class Outer<E> {
    inner class Prop<T>
    inner class Marker
    inner class Pair<U>(val item: U)
}

@JvmName("fixedProp")
fun <E> Outer<E>.Prop<Double?>.digits(): String = "fixed"
@JvmName("boundedProp")
fun <E, T : Amount> Outer<E>.Prop<T?>.digits(): T = error("unused")

@JvmName("fixedMarker")
fun Outer<Double>.Marker.digits(): String = "fixed"
@JvmName("boundedMarker")
fun <T : Amount> Outer<T>.Marker.digits(): T = error("unused")

fun property(p: Outer<String>.Prop<Money?>): Money = p.digits()
fun enclosing(p: Outer<Money>.Marker): Money = p.digits()

fun Outer<Double>.Marker.onlyDouble(): String = "double"
fun correct(p: Outer<Double>.Marker): String = p.onlyDouble()
fun incorrect(p: Outer<Money>.Marker) { p.onlyDouble() } //~ K06011

fun <T : Amount> Outer<T>.Marker.onlyAmount(): T = error("unused")
fun wrongBound(p: Outer<String>.Marker) { p.onlyAmount() } //~ K06011

fun constructed(o: Outer<Money>): Money = o.Marker().digits()
fun constructedGeneric(o: Outer<String>): Money = o.Prop<Money?>().digits()
fun constructedWrong(o: Outer<Money>) { o.Marker().onlyDouble() } //~ K06011
fun implicit(o: Outer<Money>): Money = with(o) { Marker().digits() }
class MoneyOuter : Outer<Money>() {
    fun bare(): Money = Marker().digits()
}

class Scope {
    @JvmName("fixedMember")
    fun <E> Outer<E>.Prop<Double?>.select(): String = "fixed"
    @JvmName("boundedMember")
    fun <E, T : Amount> Outer<E>.Prop<T?>.select(): T = error("unused")
    fun selected(p: Outer<String>.Prop<Money?>): Money = p.select()
    fun Outer<Double>.Marker.onlyMember(): String = "double"
    fun wrong(p: Outer<Money>.Marker) { p.onlyMember() } //~ K06011
}

@JvmName("fixedPair")
fun Outer<Double>.Pair<String>.pick(): String = "fixed"
@JvmName("boundedPair")
fun <T : Amount> Outer<T>.Pair<String>.pick(): T = error("unused")
fun inferredGeneric(o: Outer<Money>): Money = o.Pair("text").pick()

fun localScope(p: Outer<String>.Prop<Money?>): Money {
    class LocalScope {
        @JvmName("fixedLocalMember")
        fun <E> Outer<E>.Prop<Double?>.choose(): String = "fixed"
        @JvmName("boundedLocalMember")
        fun <E, T : Amount> Outer<E>.Prop<T?>.choose(): T = error("unused")
        fun selected(): Money = p.choose()
    }
    return LocalScope().selected()
}
