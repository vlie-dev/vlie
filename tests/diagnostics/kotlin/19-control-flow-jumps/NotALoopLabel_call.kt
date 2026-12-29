//! verdict: kotlinc 2.4.20 reject h=cd8b26a99770f3cd NOT_A_LOOP_LABEL@6:29
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun f() {
    a@ run { while (true) { break@a } } //~ K19005 call
}
