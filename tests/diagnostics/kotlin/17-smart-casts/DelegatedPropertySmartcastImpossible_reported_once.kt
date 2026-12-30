// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
class Holder {
    val value: String? by lazy { null }

    fun read(): Int {
        if (value != null) {
            val length: Int = value.length
                           // ^^^^^ K17003 reported-once
            val wrong: String = length //~ K08001
            return length
        }
        return 0
    }
}
