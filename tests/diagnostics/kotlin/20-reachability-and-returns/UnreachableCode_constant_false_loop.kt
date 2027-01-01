//! enable: K20003
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun never() {
    while (false) { //~ K20003 constant-false-loop
        println()
    }
}
