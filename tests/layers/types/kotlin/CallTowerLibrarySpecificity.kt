// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

enum class Choice { A, B, C }
fun strings(a: String, b: String) = maxOf(a, b)
fun threeStrings(a: String, b: String) = minOf(a, b, "x")
fun choices(a: Choice, b: Choice) = maxOf(a, b, Choice.C)
fun twoChoices(a: Choice, b: Choice) = minOf(a, b)
