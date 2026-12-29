// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun f(c: Boolean, d: Boolean) {
    val x = if (c) {
        if (d) 1 //~ K01067 value-branch
    } else 2
}
