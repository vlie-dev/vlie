//! tests: K19010 loop-in-lambda
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=4efc92a6c89f5611
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun plain(block: () -> Unit) = block()

fun f(c: Boolean) {
    plain {
        a@ while (c) { break@a }
    }
}
