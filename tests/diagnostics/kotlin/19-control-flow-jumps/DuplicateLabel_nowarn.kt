//! options: -nowarn
//! tests: K19008 nowarn
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=685f3dedd3a4fadf
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun f(c: Boolean) {
    a@ while (c) {
        a@ while (c) { break@a }
    }
}
