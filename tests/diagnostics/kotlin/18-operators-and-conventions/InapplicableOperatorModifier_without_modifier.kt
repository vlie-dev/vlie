//! tests: K18002 without-modifier
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class Y {
    fun plus(a: Int, b: Int): Y = this
    fun plusAssign(n: Int): Int = n
    fun compareTo(o: Y): String = ""
}
