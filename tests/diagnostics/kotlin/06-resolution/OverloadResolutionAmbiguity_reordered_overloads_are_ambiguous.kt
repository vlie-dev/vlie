//! tests: K06008 reordered-overloads-are-ambiguous
//! verdict: kotlinc 2.4.20 reject h=74c073935bacd2ab OVERLOAD_RESOLUTION_AMBIGUITY@8:14
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun select(first: String, second: Int) = first.length + second
fun select(second: Int, first: String) = second + first.length

fun call() = select(first = "x", second = 1) //~ K06008
