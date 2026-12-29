// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun f(x: Int): Int = when (var y = x) { //~ K22005 recovery
    else -> {
        val s: Int = "text" //~ K08001
        s
    }
}
