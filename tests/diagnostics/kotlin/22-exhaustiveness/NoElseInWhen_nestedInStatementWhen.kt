//! tests: K22006 nested-when-in-statement-when
//! verdict: kotlinc 2.5.0 reject h=d9f88af334e7bc50 NO_ELSE_IN_WHEN@6:11 NO_ELSE_IN_WHEN@7:9
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun f(a: Boolean, b: Boolean) {
    when (when (a) { true -> 1 }) { //~ K22006
        when (b) { true -> 1 } -> {} //~ K22006
    }
}
