//! tests: K06008 package-qualified-overload-ambiguity
//! verdict: kotlinc 2.4.20 reject h=034bf532a4231f45 OVERLOAD_RESOLUTION_AMBIGUITY@21:39
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// ===== file: lib/Api.kt =====
package lib

interface Left
interface Right
class Both : Left, Right
class OnlyLeft : Left

fun pick(x: Left): Int = 1
fun pick(x: Right): Int = 2

// ===== file: Use.kt =====
package use

fun unique(a: lib.OnlyLeft): Int = lib.pick(a)

fun ambiguous(b: lib.Both): Int = lib.pick(b)
                               // ^^^^^^^^^^^ K06008
