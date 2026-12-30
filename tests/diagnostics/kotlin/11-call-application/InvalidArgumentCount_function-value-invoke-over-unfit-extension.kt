//! tests: K11002 function-value-invoke-over-unfit-extension
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class Tag

operator fun Tag.invoke(n: Int): Int = n

fun written(plain: () -> Int, one: (Int) -> Int) {
    plain.invoke(1) //~ K11002
    one.invoke() //~ K11002
    one.invoke("") //~ K11003
    one.invoke(1)
}

fun nullable(plain: (() -> Int)?) {
    plain?.invoke(1) //~ K11002
}

fun parenthesized() {
    val sum = 1.(fun() = 1)() != 2 //~ K11002
}
