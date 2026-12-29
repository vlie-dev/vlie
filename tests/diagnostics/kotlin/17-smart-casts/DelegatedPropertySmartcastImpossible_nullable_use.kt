//! tests: K17003 nullable-use
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
class Holder {
    val value: String? by lazy { null }

    fun read(): String? {
        if (value != null) {
            val copy: String? = value
            println("$value $copy ${value?.length}")
            return value
        }
        return null
    }
}
