//! enable: K20003
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun pick(c: Boolean) {
    if (c) return else throw IllegalStateException()
    println()
 // ^ K20003 after-both-branches-jump
}
