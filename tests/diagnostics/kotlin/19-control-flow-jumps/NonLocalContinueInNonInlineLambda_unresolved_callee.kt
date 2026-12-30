//! verdict: kotlinc 2.4.20 reject h=61bfa109a8586954 UNRESOLVED_REFERENCE@7:9 BREAK_OR_CONTINUE_JUMPS_ACROSS_FUNCTION_BOUNDARY@7:19
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun f(c: Boolean) {
    while (c) {
        unknown { continue } //~ K06004
//~^ K19011 unresolved-callee
    }
}
