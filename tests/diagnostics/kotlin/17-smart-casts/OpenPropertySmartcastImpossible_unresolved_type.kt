//! tests: K17004 unresolved-type
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
open class Holder {
    open val value: Missing? = null //~ K06001

    fun read() {
        if (value != null) consume(value)
    }
}

fun consume(value: Any) = value
