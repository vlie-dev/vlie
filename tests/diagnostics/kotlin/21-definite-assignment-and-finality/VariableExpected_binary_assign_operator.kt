//! tests: K21003 binary-assign-operator
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun add() {
    mutableListOf(1) += 2
    mutableMapOf(1 to 2) += 3 to 4
}
