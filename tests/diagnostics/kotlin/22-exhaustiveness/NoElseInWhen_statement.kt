//! expect: none
//! tests: K22006 statement
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun f(flag: Boolean) {
    when {
        flag -> {}
    }
    when {
        flag -> {}
    }
}
