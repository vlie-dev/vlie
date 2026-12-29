//! tests: K21001 captured-after-assignment
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// The local is assigned where the lambda and the local function appear, and a
// local function that calls itself reads no unassigned local.
fun assigned(c: Boolean) {
    val x: Int
    x = 1
    run { println(x) }
    fun countdown(n: Int) {
        if (n > 0) countdown(n - x)
    }
    countdown(3)
}

class Later {
    val p: Int
    val read = { p }

    init {
        p = 1
    }
}
