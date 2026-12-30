// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun f(x: Int, c: Boolean): Int = when (x) {
    1, 2 if c -> 1 //~ K22007 recovery
    else -> {
        val s: Int = "text" //~ K08001
        s
    }
}
