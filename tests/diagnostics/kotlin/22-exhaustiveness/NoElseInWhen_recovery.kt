// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun f(c: Boolean): Int = when { //~ K22006 recovery
    c -> {
        val s: Int = "text" //~ K08001
        s
    }
}
