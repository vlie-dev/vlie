//! tests: K17005 unresolved-type
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun read(start: Missing?) { //~ K06001
    var value = start
    val clear = { value = null }
    if (value != null) consume(value)
    clear()
}

fun consume(value: Any) = value
