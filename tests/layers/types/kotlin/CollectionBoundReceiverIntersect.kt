// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun <T, C : Collection<T>> C?.intersectVararg(vararg expected: T) =
    this!!.intersect(setOf(expected))

fun <T> intersectArray(xs: Collection<T>, ys: Array<out T>) = xs.intersect(setOf(ys))

fun <T, C : Collection<T>> C.intersectSet(ys: Set<T>) = intersect(ys)
