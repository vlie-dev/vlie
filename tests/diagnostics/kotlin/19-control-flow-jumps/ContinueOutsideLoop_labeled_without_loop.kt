//! verdict: kotlinc 2.4.20 reject h=e3e86bb19131b544 BREAK_OR_CONTINUE_OUTSIDE_A_LOOP@6:14
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun f() {
    a@ run { continue@a } //~ K19002 labeled-without-loop
}
