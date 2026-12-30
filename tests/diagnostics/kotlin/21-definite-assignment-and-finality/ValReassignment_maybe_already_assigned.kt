// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun twice(c: Boolean) {
    val x: Int
    if (c) x = 1
    x = 2 //~ K21002 maybe-already-assigned
    println(x)
}
