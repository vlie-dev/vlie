//! expect: none
//! tests: K22005 val-subject
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun f(x: Int): Int = when (val y = x) {
    else -> y
}
