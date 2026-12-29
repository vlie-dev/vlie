// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun read() {
    val x: Int
    try {
        x = 1
    } catch (e: Exception) {
        println(x) //~ K21001 catch-of-assigning-try
    }
}
