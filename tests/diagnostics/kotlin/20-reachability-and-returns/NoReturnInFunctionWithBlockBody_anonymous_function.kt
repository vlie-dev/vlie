// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun nested(c: Boolean) {
    val pick = fun(): Int {
        if (c) return 1
    } //~ K20001 anonymous-function
    val done = fun(): Int {
        return 2
    }
    println(pick() + done())
}
