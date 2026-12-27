// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun sumRows(grid: Array<IntArray>) = grid.sumOf { it.sum() }
fun sumWide(grid: Array<IntArray>) = grid.sumOf { row -> row.sum().toLong() }
