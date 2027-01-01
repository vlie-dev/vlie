//! enable: K20003
//! tests: K20003 non-constant-condition
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun spin() {
    val on = true
    while (on) {
    }
    println()
}

fun choose() {
    if (true) return
    println()
}
