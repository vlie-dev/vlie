// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun read(start: String?): Int {
    var value = start
    val clear = { value = null }
    if (value != null) {
        val length: Int = value.length
                       // ^^^^^ K17005 reported-once
        val wrong: String = length //~ K08001
        clear()
        return length
    }
    return 0
}
