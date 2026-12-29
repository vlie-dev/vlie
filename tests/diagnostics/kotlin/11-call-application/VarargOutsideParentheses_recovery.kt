//! verdict: kotlinc 2.4.20 reject h=33676c1cd4a1faf7 NO_VALUE_FOR_PARAMETER@14:5 TOO_MANY_ARGUMENTS@15:23 NO_VALUE_FOR_PARAMETER@16:5 NO_VALUE_FOR_PARAMETER@17:5 NO_VALUE_FOR_PARAMETER@18:5 TOO_MANY_ARGUMENTS@19:35 VARARG_OUTSIDE_PARENTHESES@20:18 INITIALIZER_TYPE_MISMATCH@24:20
//! tests: K11011 recovery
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

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
