//! verdict: kotlinc 2.4.20 reject h=6b99a2fd79877780 UNRESOLVED_REFERENCE_WRONG_RECEIVER@27:43
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

interface Amount
class Money : Amount
class Outer<E> {
    inner class Prop<T>
    inner class Marker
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
