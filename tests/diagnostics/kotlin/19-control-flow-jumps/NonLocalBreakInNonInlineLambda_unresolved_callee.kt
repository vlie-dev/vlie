//! verdict: kotlinc 2.4.20 reject h=4fc3e296ba4c72db UNRESOLVED_REFERENCE@7:9 BREAK_OR_CONTINUE_JUMPS_ACROSS_FUNCTION_BOUNDARY@7:19
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun f(c: Boolean) {
    while (c) {
        unknown { break } //~ K06004
//~^ K19010 unresolved-callee
    }
}
