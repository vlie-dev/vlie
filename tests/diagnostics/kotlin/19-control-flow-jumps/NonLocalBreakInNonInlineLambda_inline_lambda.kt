//! tests: K19010 inline-lambda
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=425c459a9f0cdbe4
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

inline fun now(block: () -> Unit) = block()

fun f(c: Boolean, xs: List<Int>) {
    while (c) {
        now { break }
        xs.forEach { break }
    }
    now {
        while (c) { break }
    }
}
