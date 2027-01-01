//! enable: K20003
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun spin() {
    do {
    } while (true)
    println()
 // ^ K20003 after-infinite-loop
}
