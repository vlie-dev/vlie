//! expect: none
//! tests: K22007 guard-with-subject
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun f(x: Int, c: Boolean): Int = when (x) {
    1 if c -> 1
    else if c -> 2
    else -> 0
}
