//! verdict: kotlinc 2.4.20 reject h=63ebc2d930144b2c NO_VALUE_FOR_PARAMETER@13:5 TOO_MANY_ARGUMENTS@14:23 NO_VALUE_FOR_PARAMETER@15:5 NO_VALUE_FOR_PARAMETER@16:5 NO_VALUE_FOR_PARAMETER@17:5 TOO_MANY_ARGUMENTS@18:35 VARARG_OUTSIDE_PARENTHESES@19:18
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun withDefault(a: Int, b: Int = 1) {}
fun withNonTrailingDefault(a: Int = 0, b: String) {}
fun withVararg(a: Int, vararg xs: Int) {}
fun nonTrailingVararg(vararg xs: Int, tag: String) {}
fun trailingLambdaDup(a: Int = 1, block: () -> Unit) {}
fun varargLambda(vararg blocks: () -> Unit) {}

fun use() {
    withDefault() //~ K11002 missing-required-before-default
    withDefault(1, 2, 3) //~ K11002 too-many-with-default
    withNonTrailingDefault() //~ K11002 missing-required-after-default
    withVararg() //~ K11002 missing-required-before-vararg
    nonTrailingVararg(1, 2) //~ K11002 missing-required-after-vararg
    trailingLambdaDup(block = {}) {} //~ K11005 duplicate-trailing-lambda
    varargLambda {} //~ K11011 vararg-trailing-lambda
}
