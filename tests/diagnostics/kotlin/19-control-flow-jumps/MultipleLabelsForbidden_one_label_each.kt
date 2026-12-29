//! tests: K19007 one-label-each
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=274ee63910ba7806
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun f(c: Boolean) {
    a@ while (c) {
        b@ while (c) { break@a }
    }
    val x = d@ (e@ 2)
}
