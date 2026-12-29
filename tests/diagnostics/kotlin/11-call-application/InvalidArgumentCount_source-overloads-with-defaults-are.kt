//! tests: K11002 source-overloads-with-defaults-are
//! verdict: kotlinc 2.4.20 accept h=ca848d5f006d23b7
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun top(a: String, b: Int = 0) = a.length + b
fun top(a: Regex) = a.pattern.length
fun String.choose(a: String, b: Int = 0) = length + a.length + b
fun String.choose(a: Char, b: Int = 0) = length + a.code + b
fun String.choose(a: Regex) = length + a.pattern.length

fun callTop() = top("y")
fun callExtension() = "x".choose("y")
