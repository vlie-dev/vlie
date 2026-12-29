// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun subject(m: Missing) { //~ K06001
    val x: Int
    when (m) {
        is String -> x = 1
    }
    println(x) //~ K21001 unresolved-when-subject
}
