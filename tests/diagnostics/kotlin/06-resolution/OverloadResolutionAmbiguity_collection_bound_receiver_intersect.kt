//! tests: K06008 collection-bound-receiver-intersect
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=3bd2ca49c429637e
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// A receiver whose type is a type parameter bounded by a collection selects the
// iterable `intersect`, with a common element type, whatever the element type of
// its argument: the array and primitive-array overloads take no collection.
fun <T, C : Collection<T>> C?.intersectVararg(vararg expected: T) =
    this!!.intersect(setOf(expected))

fun <T> intersectArray(xs: Collection<T>, ys: Array<out T>) = xs.intersect(setOf(ys))

fun <T, C : Collection<T>> C.intersectSet(ys: Set<T>) = intersect(ys)

fun <T, C : Collection<T>> C.intersectExplicit(ys: Set<T>) = this.intersect(ys)

fun <T, L : List<T>> L.intersectList(ys: Array<out T>) = intersect(listOf(ys))

fun <T, C : Collection<T>> C?.intersectSafeCall(vararg expected: T) =
    this?.intersect(setOf(expected))

fun <T, C : Collection<T>, S : C> S.intersectChainedBound(ys: Set<T>) = this.intersect(ys)

fun <A : Collection<Int>, B : A, C : B, D : C, E : D, F : E, G : F, H : G, I : H>
    I.intersectNineVarChain(ys: Set<Int>) = this.intersect(ys)

typealias IntCollection = Collection<Int>

fun <C : IntCollection> C.intersectTypeAlias(ys: Set<Int>) = this.intersect(ys)

fun <T : Comparable<T>> intersectIntersection(x: T, ys: Set<Any?>): Set<Any?> =
    if (x is Collection<*>) x.intersect(ys) else emptySet()

fun <T> intersectMultiBound(x: T, ys: Set<Any?>): Set<Any?> where T : CharSequence, T : Collection<*> =
    x.intersect(ys)

fun Iterable<Int>.chooseByElem(): Int = 0
fun Iterable<String>.chooseByElem(): String = ""
fun <C : Collection<Int>> C.chooseInt(): Int = this.chooseByElem()

fun Iterable<Int>.labeled(): Int = 1

fun <C : Collection<Int>> C.localAndValueExtensions(
    onCollection: Collection<Int>.() -> Int,
    labeled: Array<Int>.() -> Int,
): Int {
    fun Collection<Int>.localCol(): Int = size
    val a: Int = localCol()
    val b: Int = this.localCol()
    val c: Int = onCollection()
    val d: Int = this.onCollection()
    val e: Int = this.labeled()
    return a + b + c + d + e
}

fun <C : Collection<Int>> C.unrelatedLocalDoesNotHideExtension(): Int {
    fun Array<Int>.labeled(): Int = 2
    return labeled() + this.labeled()
}
