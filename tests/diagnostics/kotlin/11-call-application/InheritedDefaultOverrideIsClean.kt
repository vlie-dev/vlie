//! verdict: kotlinc 2.4.20 accept h=35abea45b7d28b63
//! expect: none
//! tests: K11002 inherited-default-override
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

open class Base {
    open fun compute(x: Int = 1, block: (String) -> Int = { it.length }): Int = x + block("a")
}

class Derived : Base() {
    override fun compute(x: Int, block: (String) -> Int): Int = x + block("b")

    fun inside(): Int = compute() + compute { it.length }
}

fun use(d: Derived): Int {
    val a: Int = d.compute()
    val b: Int = d.compute { it.length }
    val c: Int = d.compute(x = 2)
    return a + b + c + d.inside()
}
