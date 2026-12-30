//! tests: K11007 stdlib-reordered-arguments-are
//! verdict: kotlinc 2.4.20 accept h=f001539d48cafc72
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun replace() = "a".replace(ignoreCase = true, oldValue = "a", newValue = "b")
fun indexOf() = "a".indexOf(startIndex = 0, string = "a", ignoreCase = true)
fun windowed() = listOf(1).windowed(partialWindows = false, size = 2, step = 1)
