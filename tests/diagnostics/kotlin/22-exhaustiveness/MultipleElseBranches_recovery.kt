//! varies: K22003 the entry that follows is another else with a type error
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun f(x: Int): Int = when (x) {
    else -> 2 //~ K22003 else-before-entry
    else -> { //~ K22002 recovery
        val s: Int = "text" //~ K08001
        s
    }
}
