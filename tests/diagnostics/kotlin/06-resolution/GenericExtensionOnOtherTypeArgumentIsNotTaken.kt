//! verdict: kotlinc 2.4.20 reject h=76beb0c150fda0e7 UNRESOLVED_REFERENCE_WRONG_RECEIVER@13:9
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
class Box<T>

fun <R> Box<Int>.describe(render: (Int) -> R): R = null!!

fun fitting(box: Box<Int>) {
    box.describe<Int> { it }
}

fun other(box: Box<String>) {
    box.describe<Int> { value: Int -> value } //~ K06011 receiver-type-argument
}
