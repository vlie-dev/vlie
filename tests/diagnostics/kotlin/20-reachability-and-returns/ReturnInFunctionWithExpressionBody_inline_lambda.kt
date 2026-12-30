//! language-version: 2.5
//! verdict: kotlinc 2.5.0 reject h=4f71f2c892b87ce7 RETURN_IN_FUNCTION_WITH_EXPRESSION_BODY_AND_IMPLICIT_TYPE@5:40 RETURN_IN_FUNCTION_WITH_EXPRESSION_BODY_AND_IMPLICIT_TYPE@7:37
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun each(xs: List<Int>) = xs.forEach { return } //~ K20002 inline-lambda

fun once(c: Boolean) = run { if (c) return } //~ K20002 inline-lambda

fun typed(c: Boolean): Unit = run { if (c) return }
