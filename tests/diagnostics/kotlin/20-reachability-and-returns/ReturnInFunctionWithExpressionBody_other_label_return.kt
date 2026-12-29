//! language-version: 2.5
//! tests: K20002 other-label-return
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=b3bf80fef8901ae4
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun each(xs: List<Int>) = xs.forEach { return@forEach }

fun once(c: Boolean) = run { if (c) return@run }
