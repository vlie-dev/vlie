//! tests: K19001 loop-body
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=0b23a9368e0750d6
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun f(c: Boolean, xs: List<Int>) {
    while (c) { break }
    for (x in xs) { if (x > 0) break }
    do { if (c) break } while (c)
    do { } while (run { if (c) break; c })
    while (c) { when { c -> break } }
    while (c) { run { break } }
}
