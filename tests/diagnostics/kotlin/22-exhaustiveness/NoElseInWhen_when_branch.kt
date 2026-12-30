// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun f(c: Boolean, d: Boolean) {
    val x = when {
        c -> when { d -> 1 } //~ K22006 when-branch
        else -> 2
    }
}
