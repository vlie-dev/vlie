//! verdict: kotlinc 2.5.0 reject h=d98125a45d040584 COMPONENT_FUNCTION_ON_NULLABLE@7:48
//! tests: K12010 nullable-missing-component
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

operator fun <A> Pair<A, A>?.component1(): A? = this?.first
fun invalid(p: Pair<Int, Int>?) { val (a, b) = p; println("$a$b") } //~ K12010
