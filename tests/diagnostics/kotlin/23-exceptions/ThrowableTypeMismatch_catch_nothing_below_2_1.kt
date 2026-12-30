//! language-version: 2.0
//! expect: none
//! tests: K23001 catch-nothing-below-2-1
//! verdict: kotlinc 2.4.21 accept h=590db800823fcee2
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun f() {
    try {
        println()
    } catch (e: Nothing) {
    }
}
