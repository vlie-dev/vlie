//! tests: K17001 unresolved-type
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
class Holder {
    var value: Missing? = null //~ K06001

    fun read() {
        if (value != null) consume(value)
        if (value is Gone) consume(value) //~ K06001
    }
}

fun consume(value: Any) = value
