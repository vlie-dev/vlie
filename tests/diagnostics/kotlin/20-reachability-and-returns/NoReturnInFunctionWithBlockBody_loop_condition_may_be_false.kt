// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun whileLoop(c: Boolean): Int {
    while (c) {
        return 1
    }
} //~ K20001 loop-condition-may-be-false

fun forLoop(): Int {
    for (i in 0..1) {
        return i
    }
} //~ K20001 loop-condition-may-be-false
