//! verdict: kotlinc 2.5.0 reject h=2b67f1d72d892d75 UNSAFE_CALL@8:32 INITIALIZER_TYPE_MISMATCH@10:29 SMARTCAST_IMPOSSIBLE@21:27 INITIALIZER_TYPE_MISMATCH@23:29
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun read(start: String?): Int {
    var value = start
    val clear = { value = null }
    if (value != null) {
        val length: Int = value.length
                       // ^^^^^ K12004 alias-written-by-closure
        val wrong: String = length //~ K08001
        clear()
        return length
    }
    return 0
}

fun readExplicitType(start: String?): Int {
    var value: String? = start
    val clear = { value = null }
    if (value != null) {
        val length: Int = value.length
                       // ^^^^^ K17005 reported-once
        val wrong: String = length //~ K08001
        clear()
        return length
    }
    return 0
}
