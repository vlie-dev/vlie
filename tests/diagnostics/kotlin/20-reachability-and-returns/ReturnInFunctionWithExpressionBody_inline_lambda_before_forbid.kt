//! language-version: 2.4
//! tests: K20002 inline-lambda
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=3ae7a4753b0ead6a RETURN_IN_FUNCTION_WITH_EXPRESSION_BODY_WARNING@7:40
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun each(xs: List<Int>) = xs.forEach { return }
