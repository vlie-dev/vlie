//! tests: K19011 inline-lambda
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=1acf6a4ddf859ce8
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

inline fun now(block: () -> Unit) = block()

fun f(c: Boolean, xs: List<Int>) {
    while (c) {
        now { continue }
        xs.forEach { continue }
    }
    now {
        while (c) { continue }
    }
}
