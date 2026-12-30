//! verdict: kotlinc 2.4.20 reject h=eb5487a96890abbd BREAK_OR_CONTINUE_OUTSIDE_A_LOOP@6:14 BREAK_OR_CONTINUE_OUTSIDE_A_LOOP@10:5
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun f() {
    a@ run { break@a } //~ K19001 labeled-without-loop
}

fun g() {
    break@nowhere //~ K19001 labeled-without-loop
}
