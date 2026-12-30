//! tests: K11002 stdlib-split-vararg-defaults-are
//! verdict: kotlinc 2.4.20 accept h=709019eee799dd95
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun positional() = "a,b".split(",")
fun multiple() = "a,b;c".split(',', ';')
fun spread() = "a,b".split(*arrayOf(","))
fun named() = "a,b".split(",", ignoreCase = true)
fun namedArray() = "a,b".split(delimiters = arrayOf(","))
fun namedPrimitiveArray() = "a,b".split(delimiters = charArrayOf(','))
fun namedPrimitiveSequence(cs: CharArray) = "a,b".splitToSequence(delimiters = cs)
fun allArguments() = "a,b".split(",", ignoreCase = true, limit = 2)
fun allArgumentsWithSpread() = "a,b".split(*arrayOf(","), limit = 2, ignoreCase = true)
