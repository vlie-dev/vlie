//! tests: K11003 explicit-type-argument-callback-targeting
//! verdict: kotlinc 2.4.20 reject h=781c3c7d815d2843 INITIALIZER_TYPE_MISMATCH@22:21
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class Box {
    fun pick(f: (Int) -> String): String = f(1)
}
fun <T> Box.pick(f: (String) -> T): T = f("abc")

fun same(f: (Int) -> String): String = f(1)
fun <T> same(f: (String) -> T): T = f("abc")

fun <A, B> multi(f: (Int) -> String): String = f(1)
fun <T> multi(f: (String) -> T): T = f("abc")

fun useExtension(b: Box): Int = b.pick<Int> { it.length }
fun useMember(b: Box): String = b.pick { it.toString() }
fun useSame(): Int = same<Int> { it.length }
fun useMulti(): Int = multi<Int> { it.length }
fun wrongCallback(b: Box): String {
    val bad: String = b.pick<Int> { it.length } //~ K08001
    return bad
}
