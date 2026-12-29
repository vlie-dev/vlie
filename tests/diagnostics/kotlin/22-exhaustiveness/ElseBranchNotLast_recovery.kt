// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun f(x: Int): Int = when (x) {
    else -> 2 //~ K22003 recovery
    1 -> {
        val s: Int = "text" //~ K08001
        s
    }
}
