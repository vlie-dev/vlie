//! expect: none
//! tests: K22006 else-branch
//! tests: K22003 else-last
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun f(c: Boolean): Int = when {
    c -> 1
    else -> 0
}
