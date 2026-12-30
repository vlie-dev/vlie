// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun f(c: Boolean) {
    val x = try {
        2
    } catch (e: Exception) {
        when { c -> 1 } //~ K22006 try-value
    }
}
