// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun outer(c: Boolean) {
    fun local(): Int {
        if (c) return 1
    } //~ K20001 local-function
    local()
}

class Holder {
    val block = run {
        fun inner(): String {
        } //~ K20001 local-function
        1
    }
}
