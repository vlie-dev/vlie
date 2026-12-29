//! tests: K06008 vararg-overload-genuine-ambiguity
//! verdict: kotlinc 2.4.20 reject h=f43272b101a3475e OVERLOAD_RESOLUTION_AMBIGUITY@13:31
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

interface Left
interface Right
class Both : Left, Right

fun pick(vararg x: Left): Int = 1
fun pick(vararg x: Right): Int = 2

fun ambiguous(b: Both): Int = pick(b)
                           // ^^^^^^^ K06008
