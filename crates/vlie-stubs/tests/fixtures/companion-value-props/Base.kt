// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
package lib

@JvmInline
value class Meter(val raw: Long)

open class Base {
    companion object {
        const val LIMIT: UInt = 5u
        val ZERO: Meter = Meter(0L)
    }
}
