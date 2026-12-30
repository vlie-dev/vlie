//! tests: K20001 finally-returns
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun value(): Int {
    try {
        println()
    } finally {
        return 1
    }
}
