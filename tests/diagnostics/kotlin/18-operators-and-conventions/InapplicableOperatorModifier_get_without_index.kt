// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class V {
    operator fun get(): V = this //~ K18002 get-without-index
    operator fun set(value: Int) {} //~ K18002 set-without-index
    operator fun set(i: Int, value: Int = 1) {} //~ K18002 set-default-value
    operator fun set(i: Int, vararg value: String) {} //~ K18002 set-default-value
}
