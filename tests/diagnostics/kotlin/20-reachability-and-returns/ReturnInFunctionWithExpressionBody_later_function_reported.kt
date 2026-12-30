//! language-version: 2.2
//! verdict: kotlinc 2.4.20 reject h=ba3457a91eb7a10d RETURN_IN_FUNCTION_WITH_EXPRESSION_BODY@5:37 RETURN_IN_FUNCTION_WITH_EXPRESSION_BODY@7:27
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun first(x: Int): Int = if (x > 0) return 1 else 0 //~ K20002 later-function-reported

fun second(x: Int): Int = return x //~ K20002 later-function-reported
