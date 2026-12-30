//! language-version: 2.2
//! verdict: kotlinc 2.5.0 reject h=475c647f6bf40cfd RETURN_IN_FUNCTION_WITH_EXPRESSION_BODY@5:36
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun sign(x: Int): Int = if (x > 0) return@sign 1 else 0 //~ K20002 labeled-return
