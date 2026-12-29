//! tests: K11002 local-and-invoke-mapping
//! verdict: kotlinc 2.4.20 accept h=31901965058678cb
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun ((Int) -> String).invoke(s: String): Int = s.length

class Grid {
    operator fun get(vararg idx: Int, scale: Int = 1): Int = idx.size * scale
    operator fun set(vararg idx: Int, scale: Int = 1, value: Int) {}
}

class Num(val n: Int) {
    operator fun get(a: Int, b: Int): Int = n + a + b
}

operator fun Num.get(a: Int): Int = n + a

fun use(f: (Int) -> String, grid: Grid, num: Num, ints: IntArray): Int {
    fun local(a: Int = 0, block: (String) -> Int): Int = a + block("hi")
    fun localVararg(vararg xs: Int, tag: String = ""): Int = xs.size + tag.length

    val a: Int = local(block = { it.length }, a = 1)
    val b: Int = local { it.length }
    val c: Int = localVararg(1, 2, tag = "ok")
    val d: Int = localVararg(*ints, tag = "ok")
    val s: String = f.invoke(1)
    val n: Int = f.invoke("hello")
    grid[1, 2] = 5
    val g: Int = grid[1, 2]
    val p: Int = num[3]
    return a + b + c + d + s.length + n + g + p
}
