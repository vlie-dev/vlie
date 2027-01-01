//! enable: K20003
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun pick(b: Boolean) {
    when (b) {
        true -> return
        false -> return
    }
    println()
 // ^ K20003 after-exhaustive-when
}
