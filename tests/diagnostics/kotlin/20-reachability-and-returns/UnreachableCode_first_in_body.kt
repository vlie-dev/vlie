//! enable: K20003
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun twice(c: Boolean): Int {
    if (c) {
        return 1
        println()
     // ^ K20003 first-in-body
    }
    return 2
}
