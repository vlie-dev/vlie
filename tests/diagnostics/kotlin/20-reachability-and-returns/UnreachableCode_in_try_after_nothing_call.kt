//! enable: K20003
//! tests: K20003 reachable-after-catch
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun load() {
    try {
        TODO()
        println()
     // ^ K20003 in-try-after-nothing-call
    } catch (e: Exception) {
    }
    println()
}
