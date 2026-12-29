//! tests: K19011 loop-in-lambda
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=84dd7d1d8ba803e9
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun plain(block: () -> Unit) = block()

fun f(c: Boolean) {
    plain {
        a@ while (c) { continue@a }
    }
}
