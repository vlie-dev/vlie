// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

infix fun Int.join(vararg xs: Int): Int = 0 //~ K18004 recovery

fun use() {
    val joined: Int = 1.join(2)
    val s: String = 1 //~ K08001 initializer-type
}
