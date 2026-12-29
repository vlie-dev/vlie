//! verdict: kotlinc 2.4.20 reject h=5ac7edb531ba7320 NOT_A_LOOP_LABEL@7:20
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun f() {
    a@ for (x in 1..2) {}
    while (true) { break@a } //~ K19004 sibling-loop
}
