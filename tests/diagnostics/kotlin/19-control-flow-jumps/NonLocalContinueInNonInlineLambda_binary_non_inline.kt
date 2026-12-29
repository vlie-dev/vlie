//! verdict: kotlinc 2.4.20 reject h=f0d09d2235284c85 BREAK_OR_CONTINUE_JUMPS_ACROSS_FUNCTION_BOUNDARY@7:16 BREAK_OR_CONTINUE_JUMPS_ACROSS_FUNCTION_BOUNDARY@8:18
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun f(c: Boolean) {
    while (c) {
        lazy { continue } //~ K19011 binary-non-inline
        Thread { continue } //~ K19011 binary-non-inline
    }
}
