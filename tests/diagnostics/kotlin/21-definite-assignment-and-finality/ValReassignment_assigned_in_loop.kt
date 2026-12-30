// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun loop(c: Boolean) {
    val x: Int
    while (c) {
        x = 1 //~ K21002 assigned-in-loop
    }
}
