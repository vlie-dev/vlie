// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class V

operator fun plus(o: V): V = o //~ K18002 top-level
operator fun invoke() {} //~ K18002 top-level

fun local() {
    operator fun plus(o: Int): Int = o //~ K18002 local-function
    operator fun V.unaryPlus(): V = this
}
