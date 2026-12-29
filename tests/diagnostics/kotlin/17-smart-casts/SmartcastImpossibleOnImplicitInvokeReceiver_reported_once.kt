// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun call(start: (() -> Int)?): Int {
    var callback = start
    val clear = { callback = null }
    if (callback != null) {
        val result: Int = callback()
                       // ^^^^^^^^ K17006 reported-once
        val wrong: String = result //~ K08001
        clear()
        return result
    }
    return 0
}
