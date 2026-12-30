//! tests: K11002 explicit-type-argument-recovery-and-mapping
//! verdict: kotlinc 2.5.0 reject h=9f48df9d6802f4f5 CANNOT_INFER_PARAMETER_TYPE@16:21 INITIALIZER_TYPE_MISMATCH@16:21 WRONG_NUMBER_OF_TYPE_ARGUMENTS@16:22 CANNOT_INFER_PARAMETER_TYPE@21:21 INITIALIZER_TYPE_MISMATCH@21:21 WRONG_NUMBER_OF_TYPE_ARGUMENTS@21:22
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun <A, B> f(x: Int): Int = x
fun <T> f(x: T): T = x

fun <A, B> g(x: Int, y: Int): Int = x
fun <T> g(x: T): T = x

fun valid(): String = f<String>("ok") + g<String>("ok")

fun invalidArg(): String {
    // Recovery keeps the instantiated result and reports the incompatible call.
    val s: String = f<String>(1) //~ K11003 explicit-type-argument-recovery
    return s
}

fun wrongArity(): String {
    val s: String = g<String>(1, 2) //~ K11002
    return s
}
