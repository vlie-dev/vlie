// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun f(c: Boolean, d: Boolean) {
    val x = if (c) {
        println()
        when { //~ K22006 if-branch
            d -> 1
        }
    } else 2
}
