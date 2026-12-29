// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun f() {
    try {
        println()
    } catch (e: String) { //~ K23001 recovery
        e.length
        val n: Int = e //~ K08001
    }
}
