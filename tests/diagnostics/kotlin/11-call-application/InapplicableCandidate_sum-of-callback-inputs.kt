//! tests: K11003 sum-of-callback-inputs
//! verdict: kotlinc 2.4.20 accept h=2638a40f7be3eb65
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun sumRows(grid: Array<IntArray>) {
    val total: Int = grid.sumOf { it.sum() }
    val wide: Long = grid.sumOf { row -> row.sum().toLong() }
}
