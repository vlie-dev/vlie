//! tests: K17006 unresolved-type
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun call(start: Missing?) { //~ K06001
    var callback = start
    val clear = { callback = null }
    if (callback != null) callback()
    clear()
}
