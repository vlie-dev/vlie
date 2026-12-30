//! expect: none
//! verdict: kotlinc 2.5.0 accept h=1a26e5cdec4437c9
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// A declared type creates a new value with typed capture stability.
fun f(p: Int?): Int {
    var x: Int? = p
    class Change {
        fun set(n: Int) { x = n }
    }
    if (x != null) return x.inc()
    Change().set(1)
    return 0
}
