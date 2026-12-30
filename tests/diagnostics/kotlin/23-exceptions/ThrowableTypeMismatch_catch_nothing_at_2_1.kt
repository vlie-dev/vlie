//! language-version: 2.1
//! verdict: kotlinc 2.4.21 reject h=1ea8ce589d78d86c THROWABLE_TYPE_MISMATCH@8:14
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun f() {
    try {
        println()
    } catch (e: Nothing) { //~ K23001 catch-nothing-at-2-1
    }
}
