// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
class Holder {
    lateinit var value: Any

    fun length(): Int {
        if (value is String) return value.length
                                 // ^^^^^ K17001 lateinit-var
        return 0
    }
}
