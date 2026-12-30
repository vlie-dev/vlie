//! verdict: kotlinc 2.5.0 reject h=4e82eebc3d0e469d NOT_A_LOOP_LABEL@6:20
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun f(c: Boolean) {
    a@ { while (c) continue@a } //~ K19005 lambda
}
