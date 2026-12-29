//! tests: K06008 collection-bound-receiver-ambiguity
//! verdict: kotlinc 2.4.20 reject h=1706d094003eb3bd OVERLOAD_RESOLUTION_AMBIGUITY@10:51 OVERLOAD_RESOLUTION_AMBIGUITY@11:64
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// A receiver bounded by a collection still leaves two extensions ambiguous when
// one takes the more specific receiver and the other the more specific argument.
fun <T> Iterable<T>.pick(other: Iterable<T>): Int = 0
fun <T> Collection<T>.pick(other: Any): Int = 1

fun <T, C : Collection<T>> C.choose(ys: Set<T>) = pick(ys) //~ K06008
fun <T, C : Collection<T>> C.chooseExplicit(ys: Set<T>) = this.pick(ys) //~ K06008
