//! verdict: kotlinc 2.4.20 reject h=5323e55d00599048 TOO_MANY_ARGUMENTS@11:18 NO_VALUE_FOR_PARAMETER@12:9 ARGUMENT_TYPE_MISMATCH@13:16 TOO_MANY_ARGUMENTS@18:19 NO_RECEIVER_ALLOWED@22:15 TOO_MANY_ARGUMENTS@22:15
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
