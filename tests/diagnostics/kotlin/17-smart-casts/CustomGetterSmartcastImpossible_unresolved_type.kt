//! tests: K17002 unresolved-type
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
class Holder {
    val value: Missing? get() = null //~ K06001

    fun read() {
        if (value != null) consume(value)
    }
}

fun consume(value: Any) = value
