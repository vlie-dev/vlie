//! language-version: 2.2
//! verdict: kotlinc 2.4.20 reject h=7645130b9b8eb27c RETURN_IN_FUNCTION_WITH_EXPRESSION_BODY@5:36
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun sign(x: Int): Int = if (x > 0) return@sign 1 else 0 //~ K20002 labeled-return
