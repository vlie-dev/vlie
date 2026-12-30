//! verdict: kotlinc 2.5.0 accept h=c235ccd575757286
//! expect: none
//! tests: K04002 record-component-accessor
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: library/R.java =====
package library;
public record R(int id, String title) {}
// ===== file: Use.kt =====
import library.R
fun inspect(r: R): String = "${r.id}: ${r.title}"
fun invokeAccessors(r: R): String = "${r.id()}: ${r.title()}"
