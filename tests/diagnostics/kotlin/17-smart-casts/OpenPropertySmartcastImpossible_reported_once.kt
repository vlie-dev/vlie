// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
open class Holder {
    open val value: String? = null

    fun read(): Int {
        if (value != null) {
            val length: Int = value.length
                           // ^^^^^ K17004 reported-once
            val wrong: String = length //~ K08001
            return length
        }
        return 0
    }
}
