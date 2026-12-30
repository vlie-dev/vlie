//! tests: K19008 distinct-scopes
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=af22f0710ae0853c
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun f(c: Boolean) {
    a@ while (c) {}
    a@ while (c) {}
    b@ while (c) {
        val g = b@{ c }
    }
}
