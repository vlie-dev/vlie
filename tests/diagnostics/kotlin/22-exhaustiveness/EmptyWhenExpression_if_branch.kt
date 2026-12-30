// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun f(c: Boolean) {
    val x = if (c) when {} else 1 //~ K22004 if-branch
}
