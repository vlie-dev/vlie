//! verdict: kotlinc 2.4.20 accept h=7ac083d37a0be0ef
//! tests: K11002 default-parameter-changes-are
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

private const val BASE = 6

@JvmOverloads
fun f(a: Int = 1, c: Byte = 7, b: Int = BASE + 1): Int = a + c + b

fun use(): Int = f(a = 3, b = 4) + f(5) + f(b = 2)
