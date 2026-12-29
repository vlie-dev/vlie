//! tests: K19002 loop-body
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=0126da6fba36c51b
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun f(c: Boolean, xs: List<Int>) {
    while (c) { continue }
    for (x in xs) { if (x > 0) continue }
    do { continue } while (c)
}
