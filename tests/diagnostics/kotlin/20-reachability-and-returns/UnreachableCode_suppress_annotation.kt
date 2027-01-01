//! enable: K20003
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
@Suppress("UNREACHABLE_CODE")
fun quiet(): Int {
    return 1
    println()
}

fun loud(): Int {
    return 1
    println()
 // ^ K20003 suppress-annotation
}
