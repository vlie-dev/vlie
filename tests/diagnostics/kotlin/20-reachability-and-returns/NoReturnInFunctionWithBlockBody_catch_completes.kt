// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun parse(s: String): Int {
    try {
        return s.toInt()
    } catch (e: NumberFormatException) {
        println(s)
    }
} //~ K20001 catch-completes
