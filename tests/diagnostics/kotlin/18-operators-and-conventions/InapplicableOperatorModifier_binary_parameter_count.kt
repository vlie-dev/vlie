// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class V {
    operator fun plus(a: Int, b: Int): V = this //~ K18002 binary-parameter-count
    operator fun compareTo(): Int = 0 //~ K18002 binary-parameter-count
    operator fun rangeTo(): V = this //~ K18002 binary-parameter-count
    operator fun contains(): Boolean = true //~ K18002 binary-parameter-count
    operator fun timesAssign() {} //~ K18002 binary-parameter-count
}
