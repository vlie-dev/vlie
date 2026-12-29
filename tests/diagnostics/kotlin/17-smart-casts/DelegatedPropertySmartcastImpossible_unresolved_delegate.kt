//! tests: K17003 unresolved-delegate
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
class Holder {
    val value: Missing? by missing() //~ K06001
    //~^ K06004

    fun read() {
        if (value != null) consume(value)
    }
}

fun consume(value: Any) = value
