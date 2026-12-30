//! tests: K12017 sam-constructor-lv20-gate
//! verdict: kotlinc 2.4.21 accept h=2e2566d40d9e1e20 TYPE_MISMATCH_WHEN_FLEXIBILITY_CHANGES@13:42
//! language-version: 2.0
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: usage.kt =====
import java.util.function.Supplier

fun maybe(): String? = null

fun samFlexibilityLv20(): Int {
    val s: Supplier<String> = Supplier { maybe() } //~ K12017 sam-constructor-lv20-gate
    return s.get().length
}
